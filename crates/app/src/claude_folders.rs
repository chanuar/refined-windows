use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use refined_windows_core::claude_tasks::Failure;
use refined_windows_sources::{find_clones, is_clone_of};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, Result, w};

use crate::claude_link::Incoming;
use crate::claude_tasks::Places;
use crate::durable_file;
use crate::own_process;
use crate::terminal;

pub(crate) const FILE_NAME: &str = "claude-folders.json";
pub(crate) const CHOOSE_COMMAND: &str = "choose-folder";

/// What needs the disk, asked from the thread that draws.
pub(crate) enum Job {
    Save(Vec<String>),
    /// Whether these folders are still there, and what can open a session.
    Survey(Vec<String>),
    FindClones {
        repositories: Vec<String>,
        folders: Vec<String>,
        /// The ones the user chose for some repository, which may be gone.
        chosen: Vec<String>,
    },
    /// Whether the folder that is known for a failure still is the one of its repository.
    Check {
        failure: Failure,
        folder: String,
        /// The user said so, and then it only has to be there.
        is_chosen: bool,
    },
    Choose {
        title: &'static str,
        failure: Option<Failure>,
    },
    Forget,
}

/// The threads that attend to the folders, one after another. When the setting is turned off and
/// on, the one from before may still have to forget them, and both use the same file.
pub(crate) struct Attendants {
    last: Mutex<Option<JoinHandle<()>>>,
}

impl Attendants {
    pub(crate) const fn new() -> Self {
        Self {
            last: Mutex::new(None),
        }
    }

    pub(crate) fn follow_with(&self, work: impl FnOnce() + Send + 'static) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let before = last.take();
        *last = thread::Builder::new()
            .name("claude-folders".to_owned())
            .spawn(move || {
                let _ended = before.map(JoinHandle::join);
                work();
            })
            .ok();
    }
}

pub(crate) fn attend(
    file: &Path,
    jobs: &Receiver<Job>,
    is_over: impl Fn() -> bool,
    tell: impl Fn(Incoming) + Clone + Send + 'static,
) {
    let known: Vec<String> = fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    tell(Incoming::Folders(known));
    let mut waiting = VecDeque::new();
    while let Some(job) = next_job(jobs, &mut waiting) {
        match job {
            Job::Save(folders) => {
                if let Ok(bytes) = serde_json::to_vec(&folders) {
                    let _only_a_help = durable_file::replace(file, &bytes);
                }
            }
            Job::Survey(folders) => tell(Incoming::Surveyed {
                places: places(),
                gone: missing(folders),
            }),
            Job::FindClones {
                repositories,
                folders,
                chosen,
            } => tell(Incoming::Clones {
                found: as_text(find_clones(&repositories, &folders, &is_over)),
                asked: repositories,
                gone: missing(chosen),
            }),
            Job::Check {
                failure,
                folder,
                is_chosen,
            } => {
                let path = Path::new(&folder);
                let is_right = if is_chosen {
                    path.is_dir()
                } else {
                    let address = failure.address();
                    address.is_some_and(|address| is_clone_of(path, &address))
                };
                tell(Incoming::Checked {
                    failure,
                    folder,
                    is_right,
                });
            }
            Job::Choose { title, failure } => {
                let tell = tell.clone();
                let _started = thread::Builder::new()
                    .name("claude-folder".to_owned())
                    .spawn(move || {
                        let chosen = own_process::answer_of_the_user([CHOOSE_COMMAND, title]);
                        if let Some(folder) = chosen {
                            let folder = folder.trim_end_matches(['\r', '\n']).to_owned();
                            tell(Incoming::Chosen { folder, failure });
                        }
                    });
            }
            Job::Forget => {
                let _it_may_not_exist = fs::remove_file(file);
            }
        }
    }
}

/// Looking for clones can take long in a slow disk, so only what still makes sense is done.
fn next_job(jobs: &Receiver<Job>, waiting: &mut VecDeque<Job>) -> Option<Job> {
    if waiting.is_empty() {
        waiting.push_back(jobs.recv().ok()?);
    }
    waiting.extend(jobs.try_iter());
    let forgets = waiting.iter().rposition(|job| matches!(job, Job::Forget));
    waiting.drain(..forgets.unwrap_or_default());
    let job = waiting.pop_front()?;
    let is_asked_again = waiting.iter().any(|later| asks_for_all_of(later, &job));
    if is_asked_again {
        return next_job(jobs, waiting);
    }
    Some(job)
}

fn asks_for_all_of(later: &Job, job: &Job) -> bool {
    let (
        Job::FindClones {
            repositories: later,
            ..
        },
        Job::FindClones { repositories, .. },
    ) = (later, job)
    else {
        return false;
    };
    repositories.iter().all(|wanted| later.contains(wanted))
}

fn missing(mut folders: Vec<String>) -> Vec<String> {
    folders.retain(|folder| !Path::new(folder).is_dir());
    folders
}

fn as_text(clones: HashMap<String, PathBuf>) -> HashMap<String, String> {
    clones
        .into_iter()
        .filter_map(|(repository, folder)| Some((repository, folder.to_str()?.to_owned())))
        .collect()
}

fn places() -> Places {
    Places {
        app: opens_links("claude"),
        terminal: opens_links("claude-cli"),
    }
}

fn opens_links(scheme: &str) -> bool {
    // SAFETY: the names outlive the call, which only says whether the value is there.
    unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            &HSTRING::from(scheme),
            w!("URL Protocol"),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    }
    .is_ok()
}

/// The dialog brings what other programs add to it, so it has a process of its own.
pub(crate) fn choose(title: &str) -> ExitCode {
    match ask_for_a_folder(title) {
        Ok(folder) if terminal::print(&folder).is_ok() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

fn ask_for_a_folder(title: &str) -> Result<String> {
    // SAFETY: this process ends right after, so COM is never uninitialized by hand.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    // SAFETY: COM is initialized on this thread.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: `dialog` is a valid interface of this thread.
    unsafe { dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM) }?;
    // SAFETY: `dialog` is a valid interface of this thread and the title outlives the call.
    unsafe { dialog.SetTitle(&HSTRING::from(title)) }?;
    // SAFETY: `dialog` is a valid interface of this thread, and it needs no owner.
    unsafe { dialog.Show(None) }?;
    // SAFETY: `dialog` is a valid interface of this thread.
    let chosen = unsafe { dialog.GetResult() }?;
    // SAFETY: `chosen` is a valid interface, and its text is freed below.
    let path = unsafe { chosen.GetDisplayName(SIGDN_FILESYSPATH) }?;
    // SAFETY: Windows gave a text that ends in zero.
    let folder = unsafe { path.to_string() };
    // SAFETY: the text came from this allocator and nothing uses it after.
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Ok(folder?)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::claude_tasks::tests::failure;

    #[test]
    fn the_folders_come_back_until_they_are_forgotten() {
        let file = std::env::temp_dir().join(format!(
            "refined-windows-folders-{}.json",
            std::process::id()
        ));
        let known = |jobs: Vec<Job>| {
            let (sender, receiver) = mpsc::channel();
            for job in jobs {
                sender.send(job).expect("it waits");
            }
            drop(sender);
            let (told, heard) = mpsc::channel();
            attend(
                &file,
                &receiver,
                || false,
                move |incoming| {
                    told.send(incoming).expect("heard");
                },
            );
            match heard.recv() {
                Ok(Incoming::Folders(folders)) => folders,
                _ => panic!("the folders go first"),
            }
        };
        let folders = vec![r"C:\año".to_owned(), r"C:\shop".to_owned()];
        assert_eq!(known(vec![Job::Save(folders.clone())]), [""; 0]);
        assert_eq!(known(vec![Job::Forget]), folders);
        assert_eq!(known(Vec::new()), [""; 0]);
        assert!(!file.exists());
    }

    #[test]
    fn the_folders_are_forgotten_before_the_next_thread_reads_them() {
        let file =
            std::env::temp_dir().join(format!("refined-windows-turns-{}.json", std::process::id()));
        let attendants = Attendants::new();
        let (told, heard) = mpsc::channel();
        for turn in 0..20 {
            let (jobs, asked) = mpsc::channel();
            let (file, told) = (file.clone(), told.clone());
            attendants.follow_with(move || {
                attend(
                    &file,
                    &asked,
                    || false,
                    move |incoming| {
                        told.send(incoming).expect("heard");
                    },
                );
            });
            jobs.send(Job::Save(vec![format!(r"C:\{turn}")]))
                .expect("it waits");
            jobs.send(Job::Forget).expect("it waits");
        }
        let last = vec![r"C:\last".to_owned()];
        let (jobs, asked) = mpsc::channel();
        jobs.send(Job::Save(last.clone())).expect("it waits");
        drop(jobs);
        let (own_file, own) = (file.clone(), told.clone());
        attendants.follow_with(move || {
            attend(
                &own_file,
                &asked,
                || false,
                move |incoming| {
                    own.send(incoming).expect("heard");
                },
            );
        });
        drop(told);
        let known: Vec<Vec<String>> = heard
            .iter()
            .filter_map(|incoming| match incoming {
                Incoming::Folders(folders) => Some(folders),
                _ => None,
            })
            .collect();
        assert_eq!(known, vec![Vec::<String>::new(); 21]);
        let kept = fs::read(&file).expect("kept");
        fs::remove_file(&file).expect("cleanup");
        assert_eq!(kept, serde_json::to_vec(&last).expect("text"));
    }

    #[test]
    fn a_folder_is_checked_as_the_user_or_the_bar_knew_it() {
        let root =
            std::env::temp_dir().join(format!("refined-windows-check-{}", std::process::id()));
        fs::create_dir_all(root.join(".git")).expect("a folder");
        let config = "[remote \"origin\"]\n\turl = https://github.com/ana/other.git\n";
        fs::write(root.join(".git").join("config"), config).expect("a file");
        let (sender, receiver) = mpsc::channel();
        let here = root.to_string_lossy().into_owned();
        let gone = root.join("gone").to_string_lossy().into_owned();
        for (folder, is_chosen) in [(&here, true), (&here, false), (&gone, true), (&gone, false)] {
            let check = Job::Check {
                failure: failure(),
                folder: folder.clone(),
                is_chosen,
            };
            sender.send(check).expect("it waits");
        }
        drop(sender);
        let (told, heard) = mpsc::channel();
        attend(
            Path::new(r"C:\refined-windows\none.json"),
            &receiver,
            || false,
            move |incoming| told.send(incoming).expect("heard"),
        );
        fs::remove_dir_all(&root).expect("cleanup");
        let answers: Vec<bool> = heard
            .iter()
            .filter_map(|incoming| match incoming {
                Incoming::Checked { is_right, .. } => Some(is_right),
                _ => None,
            })
            .collect();
        assert_eq!(answers, [true, false, false, false]);
    }

    #[test]
    fn only_what_still_makes_sense_is_done() {
        let (sender, receiver) = mpsc::channel();
        let find = |repositories: &[&str]| Job::FindClones {
            repositories: repositories.iter().map(|&name| name.to_owned()).collect(),
            folders: Vec::new(),
            chosen: Vec::new(),
        };
        let left = |jobs: Vec<Job>| {
            for job in jobs {
                sender.send(job).expect("it waits");
            }
            let mut waiting = VecDeque::new();
            let mut left = Vec::new();
            loop {
                left.push(match next_job(&receiver, &mut waiting) {
                    Some(Job::FindClones { repositories, .. }) => repositories.join(" "),
                    Some(Job::Save(_)) => "save".to_owned(),
                    Some(Job::Forget) => "forget".to_owned(),
                    _ => panic!("another job"),
                });
                if waiting.is_empty() {
                    return left;
                }
            }
        };
        let jobs = vec![find(&["a"]), Job::Save(Vec::new()), find(&["a", "b"])];
        assert_eq!(left(jobs), ["save", "a b"]);
        assert_eq!(left(vec![find(&["a"]), find(&["b"])]), ["a", "b"]);
        let jobs = vec![find(&["a"]), Job::Save(Vec::new()), Job::Forget];
        assert_eq!(left(jobs), ["forget"]);
    }

    #[test]
    fn a_survey_tells_which_folders_are_gone() {
        let (sender, receiver) = mpsc::channel();
        let here = std::env::temp_dir().to_string_lossy().into_owned();
        let missing = r"C:\refined-windows\missing".to_owned();
        sender
            .send(Job::Survey(vec![here, missing.clone()]))
            .expect("it waits");
        drop(sender);
        let (told, heard) = mpsc::channel();
        attend(
            Path::new(r"C:\refined-windows\none.json"),
            &receiver,
            || false,
            move |incoming| told.send(incoming).expect("heard"),
        );
        let gone = heard.iter().find_map(|incoming| match incoming {
            Incoming::Surveyed { gone, .. } => Some(gone),
            _ => None,
        });
        assert_eq!(gone, Some(vec![missing]));
        assert!(!opens_links("refined-windows-none"));
    }
}
