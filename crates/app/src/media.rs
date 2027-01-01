use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::ApplicationModel::AppInfo;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as MediaProperties,
    GlobalSystemMediaTransportControlsSessionPlaybackControls as PlaybackControls,
    GlobalSystemMediaTransportControlsSessionPlaybackInfo as PlaybackInfo,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    GlobalSystemMediaTransportControlsSessionTimelineProperties as TimelineProperties,
};
use windows::Storage::Streams::IRandomAccessStream;
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, IShellItem, KF_FLAG_DEFAULT, SHCreateItemInKnownFolder,
    SIGDN_NORMALDISPLAY,
};
use windows::core::{HSTRING, Param, Result, RuntimeType};

use refined_windows_core::media::{Artwork, MediaCommand, NowPlaying, played_in};

use crate::open_windows::take_co_task_string;

const ARTWORK_SIDE: u32 = 96;
const NORMAL_SPEED: f64 = 1.0;
const TICKS_PER_SECOND: u64 = 10_000_000;
const NANOS_PER_TICK: u64 = 100;
const SECONDS_FROM_1601_TO_1970: u64 = 11_644_473_600;

pub(crate) struct MediaWatcher {
    shared: Arc<Shared>,
}

impl MediaWatcher {
    pub(crate) fn start(on_change: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let shared = Arc::new(Shared::new(Box::new(on_change)));
        let pending = Arc::downgrade(&shared);
        Manager::RequestAsync()?.when(move |manager| {
            if let (Some(shared), Ok(manager)) = (pending.upgrade(), manager) {
                shared.attach(manager);
            }
        })?;
        Ok(Self { shared })
    }

    pub(crate) fn now_playing(&self) -> Option<NowPlaying> {
        let state = self.shared.state();
        let snapshot = state.snapshot.as_ref()?;
        Some(
            snapshot
                .now_playing
                .advanced_by(snapshot.taken_at.elapsed()),
        )
    }

    pub(crate) fn send(&self, command: MediaCommand) {
        let Some(session) = self.shared.current_session() else {
            return;
        };
        let _started = match command {
            MediaCommand::TogglePlayPause => session.TryTogglePlayPauseAsync(),
            MediaCommand::Next => session.TrySkipNextAsync(),
            MediaCommand::Previous => session.TrySkipPreviousAsync(),
        };
    }
}

impl Drop for MediaWatcher {
    fn drop(&mut self) {
        let (manager, session) = {
            let mut state = self.shared.state();
            state.stopped = true;
            (state.manager.take(), state.session.take())
        };
        drop(session);
        drop(manager);
    }
}

struct Shared {
    on_change: Box<dyn Fn() + Send + Sync>,
    state: Mutex<State>,
    caches: Mutex<Caches>,
    refreshing: AtomicBool,
    refresh_wanted: AtomicBool,
    session_changed: AtomicBool,
    track_changed: AtomicBool,
}

#[derive(Default)]
struct State {
    stopped: bool,
    manager: Option<ManagerSubscription>,
    session: Option<SessionSubscription>,
    snapshot: Option<Snapshot>,
}

struct Snapshot {
    now_playing: NowPlaying,
    taken_at: Instant,
}

/// Players report where they are every few seconds, and only an open panel shows it.
fn only_moved(before: &NowPlaying, after: &NowPlaying) -> bool {
    let there = NowPlaying {
        position: after.position,
        ..before.clone()
    };
    there == *after
}

impl Shared {
    fn new(on_change: Box<dyn Fn() + Send + Sync>) -> Self {
        Self {
            on_change,
            state: Mutex::default(),
            caches: Mutex::default(),
            refreshing: AtomicBool::new(false),
            refresh_wanted: AtomicBool::new(false),
            session_changed: AtomicBool::new(false),
            track_changed: AtomicBool::new(false),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current_session(&self) -> Option<Session> {
        self.state()
            .session
            .as_ref()
            .map(|subscription| subscription.session.clone())
    }

    fn attach(self: &Arc<Self>, manager: Manager) {
        let handler = event_handler(Arc::downgrade(self), Self::follow_new_session);
        let Ok(token) = manager.CurrentSessionChanged(&handler) else {
            return;
        };
        let subscription = ManagerSubscription { manager, token };
        let rejected = {
            let mut state = self.state();
            if state.stopped {
                Some(subscription)
            } else {
                state.manager = Some(subscription);
                None
            }
        };
        drop(rejected);
        self.follow_new_session();
    }

    fn follow_new_session(self: &Arc<Self>) {
        self.session_changed.store(true, Ordering::SeqCst);
        self.request_refresh();
    }

    fn follow_track_change(self: &Arc<Self>) {
        self.track_changed.store(true, Ordering::SeqCst);
        self.request_refresh();
    }

    fn request_refresh(self: &Arc<Self>) {
        self.refresh_wanted.store(true, Ordering::SeqCst);
        loop {
            if self
                .refreshing
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            while self.refresh_wanted.swap(false, Ordering::SeqCst) {
                self.refresh();
            }
            self.refreshing.store(false, Ordering::SeqCst);
            if !self.refresh_wanted.load(Ordering::SeqCst) {
                return;
            }
        }
    }

    fn refresh(self: &Arc<Self>) {
        let has_new_session = self.session_changed.swap(false, Ordering::SeqCst);
        if has_new_session {
            self.subscribe_to_current_session();
        }
        let now_playing = self.current_session().and_then(|session| {
            let mut caches = self.caches.lock().unwrap_or_else(PoisonError::into_inner);
            if self.track_changed.swap(false, Ordering::SeqCst) || has_new_session {
                caches.artwork = None;
            }
            read_now_playing(&session, &mut caches)
        });
        let snapshot = now_playing.map(|now_playing| Snapshot {
            now_playing,
            taken_at: Instant::now(),
        });
        let only_moved = {
            let mut state = self.state();
            let only_moved = match (&state.snapshot, &snapshot) {
                (Some(before), Some(after)) => only_moved(&before.now_playing, &after.now_playing),
                (before, after) => before.is_none() && after.is_none(),
            };
            state.snapshot = snapshot;
            only_moved
        };
        if !only_moved {
            (self.on_change)();
        }
    }

    fn subscribe_to_current_session(self: &Arc<Self>) {
        let manager = self
            .state()
            .manager
            .as_ref()
            .map(|subscription| subscription.manager.clone());
        let subscription = manager
            .and_then(|manager| manager.GetCurrentSession().ok())
            .and_then(|session| SessionSubscription::new(session, &Arc::downgrade(self)).ok());
        let replaced = {
            let mut state = self.state();
            if state.stopped {
                subscription
            } else {
                std::mem::replace(&mut state.session, subscription)
            }
        };
        drop(replaced);
    }
}

fn event_handler<Sender: RuntimeType + 'static, Args: RuntimeType + 'static>(
    shared: Weak<Shared>,
    react: fn(&Arc<Shared>),
) -> TypedEventHandler<Sender, Args> {
    TypedEventHandler::new(move |_, _| {
        if let Some(shared) = shared.upgrade() {
            react(&shared);
        }
        Ok(())
    })
}

fn refresh_on<Sender: RuntimeType + 'static, Args: RuntimeType + 'static>(
    shared: &Weak<Shared>,
) -> TypedEventHandler<Sender, Args> {
    event_handler(shared.clone(), Shared::request_refresh)
}

struct ManagerSubscription {
    manager: Manager,
    token: i64,
}

impl Drop for ManagerSubscription {
    fn drop(&mut self) {
        let _removed = self.manager.RemoveCurrentSessionChanged(self.token);
    }
}

enum SessionEvent {
    MediaProperties(i64),
    PlaybackInfo(i64),
    TimelineProperties(i64),
}

struct SessionSubscription {
    session: Session,
    events: Vec<SessionEvent>,
}

impl SessionSubscription {
    fn new(session: Session, shared: &Weak<Shared>) -> Result<Self> {
        let mut subscription = Self {
            session,
            events: Vec::with_capacity(3),
        };
        let media = subscription
            .session
            .MediaPropertiesChanged(&event_handler(shared.clone(), Shared::follow_track_change))?;
        subscription
            .events
            .push(SessionEvent::MediaProperties(media));
        let playback = subscription
            .session
            .PlaybackInfoChanged(&refresh_on(shared))?;
        subscription
            .events
            .push(SessionEvent::PlaybackInfo(playback));
        let timeline = subscription
            .session
            .TimelinePropertiesChanged(&refresh_on(shared))?;
        subscription
            .events
            .push(SessionEvent::TimelineProperties(timeline));
        Ok(subscription)
    }
}

impl Drop for SessionSubscription {
    fn drop(&mut self) {
        for event in &self.events {
            let _removed = match *event {
                SessionEvent::MediaProperties(token) => {
                    self.session.RemoveMediaPropertiesChanged(token)
                }
                SessionEvent::PlaybackInfo(token) => self.session.RemovePlaybackInfoChanged(token),
                SessionEvent::TimelineProperties(token) => {
                    self.session.RemoveTimelinePropertiesChanged(token)
                }
            };
        }
    }
}

#[derive(Default)]
struct Caches {
    artwork: Option<(Track, Artwork)>,
    app_name: Option<(HSTRING, String)>,
}

#[derive(PartialEq, Eq)]
struct Track {
    title: String,
    artist: String,
}

impl Caches {
    fn artwork(&mut self, track: Track, properties: &MediaProperties) -> Option<Artwork> {
        if let Some((cached, artwork)) = &self.artwork
            && *cached == track
        {
            return Some(artwork.clone());
        }
        let artwork = decode_artwork(properties).ok().flatten()?;
        self.artwork = Some((track, artwork.clone()));
        Some(artwork)
    }

    fn app_name(&mut self, app_id: HSTRING) -> String {
        if let Some((cached, name)) = &self.app_name
            && *cached == app_id
        {
            return name.clone();
        }
        let name = friendly_app_name(&app_id);
        self.app_name = Some((app_id, name.clone()));
        name
    }
}

fn read_now_playing(session: &Session, caches: &mut Caches) -> Option<NowPlaying> {
    let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = properties.Title().ok()?.to_string_lossy();
    if title.is_empty() {
        return None;
    }
    let artist = properties
        .Artist()
        .map_or_else(|_| String::new(), |artist| artist.to_string_lossy());
    let playback = session.GetPlaybackInfo().ok();
    let playing = playback.as_ref().is_some_and(is_playing);
    let speed = playback.as_ref().map_or(NORMAL_SPEED, playback_speed);
    let controls = playback.and_then(|playback| playback.Controls().ok());
    let enabled = |read: fn(&PlaybackControls) -> Result<bool>| {
        controls
            .as_ref()
            .is_some_and(|controls| read(controls) == Ok(true))
    };
    let progress = session
        .GetTimelineProperties()
        .ok()
        .and_then(|timeline| read_progress(&timeline, playing.then_some(speed)));
    let app_name = session
        .SourceAppUserModelId()
        .map_or_else(|_| String::new(), |app_id| caches.app_name(app_id));
    let track = Track {
        title: title.clone(),
        artist: artist.clone(),
    };
    Some(NowPlaying {
        artwork: caches.artwork(track, &properties),
        title,
        artist,
        app_name,
        playing,
        speed,
        position: progress.map(|progress| progress.position),
        duration: progress.map(|progress| progress.duration),
        can_toggle: enabled(PlaybackControls::IsPlayPauseToggleEnabled),
        can_next: enabled(PlaybackControls::IsNextEnabled),
        can_previous: enabled(PlaybackControls::IsPreviousEnabled),
    })
}

fn is_playing(playback: &PlaybackInfo) -> bool {
    playback.PlaybackStatus() == Ok(PlaybackStatus::Playing)
}

fn playback_speed(playback: &PlaybackInfo) -> f64 {
    playback
        .PlaybackRate()
        .and_then(|rate| rate.Value())
        .ok()
        .filter(|rate| rate.is_finite() && *rate > 0.0)
        .unwrap_or(NORMAL_SPEED)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Progress {
    position: Duration,
    duration: Duration,
}

fn read_progress(timeline: &TimelineProperties, playing_at: Option<f64>) -> Option<Progress> {
    let timeline_ticks = TimelineTicks {
        start: timeline.StartTime().ok()?.duration,
        end: timeline.EndTime().ok()?.duration,
        position: timeline.Position().ok()?.duration,
        updated_at: timeline.LastUpdatedTime().ok()?.universal_time,
    };
    timeline_ticks.progress(now_in_ticks()?, playing_at)
}

struct TimelineTicks {
    start: i64,
    end: i64,
    position: i64,
    updated_at: i64,
}

impl TimelineTicks {
    fn progress(&self, now: i64, playing_at: Option<f64>) -> Option<Progress> {
        let length = self
            .end
            .checked_sub(self.start)
            .filter(|&length| length > 0)?;
        let played = playing_at
            .filter(|_| self.updated_at > 0)
            .map_or(Duration::ZERO, |speed| {
                played_in(
                    duration_from_ticks(now.saturating_sub(self.updated_at)),
                    speed,
                )
            });
        let duration = duration_from_ticks(length);
        Some(Progress {
            position: duration_from_ticks(self.position.saturating_sub(self.start))
                .saturating_add(played)
                .min(duration),
            duration,
        })
    }
}

fn duration_from_ticks(ticks: i64) -> Duration {
    let ticks = u64::try_from(ticks).unwrap_or(0);
    Duration::from_nanos(ticks.saturating_mul(NANOS_PER_TICK))
}

fn now_in_ticks() -> Option<i64> {
    let since_unix = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let seconds = since_unix
        .as_secs()
        .checked_add(SECONDS_FROM_1601_TO_1970)?;
    let ticks = seconds
        .checked_mul(TICKS_PER_SECOND)?
        .checked_add(u64::from(since_unix.subsec_nanos()) / NANOS_PER_TICK)?;
    i64::try_from(ticks).ok()
}

fn decode_artwork(properties: &MediaProperties) -> Result<Option<Artwork>> {
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    decode_within(&stream, ARTWORK_SIDE)
}

pub(crate) fn decode_within(
    stream: impl Param<IRandomAccessStream>,
    side: u32,
) -> Result<Option<Artwork>> {
    decode_with_size(stream, side).map(|(picture, _)| picture)
}

/// The picture no larger than `side`, and how many pixels it has.
pub(crate) fn decode_with_size(
    stream: impl Param<IRandomAccessStream>,
    side: u32,
) -> Result<(Option<Artwork>, (u32, u32))> {
    let decoder = BitmapDecoder::CreateAsync(stream)?.join()?;
    let whole = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    let (width, height) = fit_within(whole.0, whole.1, side);
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(width)?;
    transform.SetScaledHeight(height)?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?
        .DetachPixelData()?;
    let picture = Artwork::from_premultiplied_bgra(width, height, Arc::from(&pixels[..]));
    Ok((picture, whole))
}

fn fit_within(width: u32, height: u32, side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= side {
        return (width, height);
    }
    let scale = |length: u32| {
        let scaled =
            (u64::from(length) * u64::from(side) + u64::from(longest) / 2) / u64::from(longest);
        u32::try_from(scaled).unwrap_or(side).max(1)
    };
    (scale(width), scale(height))
}

pub(crate) fn friendly_app_name(app_id: &HSTRING) -> String {
    let raw_id = app_id.to_string_lossy();
    store_display_name(app_id)
        .and_then(|name| presentable_name(&name, &raw_id))
        .or_else(|| apps_folder_name(&raw_id).and_then(|name| presentable_name(&name, &raw_id)))
        .or_else(|| executable_name(&raw_id))
        .unwrap_or_default()
}

pub(crate) fn store_display_name(app_id: &HSTRING) -> Option<String> {
    AppInfo::GetFromAppUserModelId(app_id)
        .and_then(|info| info.DisplayInfo())
        .and_then(|display| display.DisplayName())
        .map(|name| name.to_string_lossy())
        .ok()
}

fn apps_folder_name(app_id: &str) -> Option<String> {
    let folder = FOLDERID_AppsFolder;
    // SAFETY: the folder id is a static GUID and the item name outlives the call.
    let item: IShellItem = unsafe {
        SHCreateItemInKnownFolder(&raw const folder, KF_FLAG_DEFAULT, &HSTRING::from(app_id))
    }
    .ok()?;
    // SAFETY: the item is a live shell item; take_co_task_string frees the returned string.
    let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
    take_co_task_string(name)
}

fn presentable_name(name: &str, app_id: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && !name.eq_ignore_ascii_case(app_id.trim())).then(|| name.to_owned())
}

fn executable_name(app_id: &str) -> Option<String> {
    let file_name = app_id.rsplit(['\\', '/']).next()?;
    let cut = file_name.len().checked_sub(".exe".len())?;
    let (stem, extension) = (file_name.get(..cut)?, file_name.get(cut..)?);
    let stem = stem.trim();
    (extension.eq_ignore_ascii_case(".exe") && !stem.is_empty()).then(|| stem.to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};

    use super::*;

    const SECOND: i64 = 10_000_000;

    fn ticks(start: i64, end: i64, position: i64, updated_at: i64) -> TimelineTicks {
        TimelineTicks {
            start,
            end,
            position,
            updated_at,
        }
    }

    #[test]
    fn progress_is_measured_from_the_start_of_the_track() {
        let progress = ticks(5 * SECOND, 65 * SECOND, 35 * SECOND, 0)
            .progress(0, None)
            .unwrap();
        assert_eq!(progress.position, Duration::from_secs(30));
        assert_eq!(progress.duration, Duration::from_secs(60));
    }

    #[test]
    fn a_playing_track_advances_since_its_last_update() {
        let timeline = ticks(0, 60 * SECOND, 10 * SECOND, 100 * SECOND);
        let playing = timeline.progress(104 * SECOND, Some(1.0)).unwrap();
        assert_eq!(playing.position, Duration::from_secs(14));
        let paused = timeline.progress(104 * SECOND, None).unwrap();
        assert_eq!(paused.position, Duration::from_secs(10));
    }

    #[test]
    fn a_faster_track_advances_at_its_speed() {
        let timeline = ticks(0, 60 * SECOND, 10 * SECOND, 100 * SECOND);
        let faster = timeline.progress(104 * SECOND, Some(1.5)).unwrap();
        assert_eq!(faster.position, Duration::from_secs(16));
    }

    #[test]
    fn progress_stays_within_the_track() {
        let timeline = ticks(0, 60 * SECOND, 50 * SECOND, 100 * SECOND);
        let late = timeline.progress(200 * SECOND, Some(1.0)).unwrap();
        assert_eq!(late.position, Duration::from_secs(60));
        let early = ticks(0, 60 * SECOND, -SECOND, 0).progress(0, None).unwrap();
        assert_eq!(early.position, Duration::ZERO);
    }

    #[test]
    fn a_track_without_length_has_no_progress() {
        assert_eq!(ticks(0, 0, 0, 0).progress(0, Some(1.0)), None);
    }

    #[test]
    fn artwork_shrinks_to_fit_and_keeps_its_shape() {
        assert_eq!(fit_within(300, 300, 96), (96, 96));
        assert_eq!(fit_within(640, 360, 96), (96, 54));
        assert_eq!(fit_within(1000, 2, 96), (96, 1));
        assert_eq!(fit_within(64, 48, 96), (64, 48));
    }

    #[test]
    fn executable_ids_become_their_file_name() {
        assert_eq!(executable_name("Player.exe").as_deref(), Some("Player"));
        assert_eq!(
            executable_name(r"C:\Tools\player.EXE").as_deref(),
            Some("player")
        );
        assert_eq!(
            executable_name("D:/Apps/Radio.exe").as_deref(),
            Some("Radio")
        );
    }

    #[test]
    fn other_app_ids_give_no_name() {
        assert_eq!(executable_name("com.example.Launcher.Client"), None);
        assert_eq!(executable_name("Vendor.Player_abc123!App"), None);
        assert_eq!(executable_name("ExampleBrowser"), None);
        assert_eq!(executable_name("0123456789ABCDEF"), None);
        assert_eq!(executable_name(".exe"), None);
        assert_eq!(executable_name(""), None);
    }

    #[test]
    fn a_resolved_name_must_differ_from_the_raw_id() {
        assert_eq!(
            presentable_name(" Example Player ", "Vendor.Player_abc123!App").as_deref(),
            Some("Example Player")
        );
        assert_eq!(
            presentable_name("com.example.launcher", "com.example.Launcher"),
            None
        );
        assert_eq!(presentable_name("  ", "Vendor.Player_abc123!App"), None);
    }

    fn private_bytes() -> usize {
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: the pseudo handle of the current process needs no setup.
        let process = unsafe { GetCurrentProcess() };
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap();
        // SAFETY: `counters` is a writable PROCESS_MEMORY_COUNTERS_EX of `size` bytes.
        unsafe {
            GetProcessMemoryInfo(
                process,
                (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
        }
        .unwrap();
        counters.PrivateUsage
    }

    #[test]
    #[ignore = "reads the media session of this machine"]
    fn reports_what_is_playing_from_a_single_threaded_apartment() {
        std::thread::spawn(|| {
            // SAFETY: this thread enters the single-threaded apartment once and leaves it below.
            unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.unwrap();
            let before = private_bytes();
            let changes = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&changes);
            let started_at = Instant::now();
            let watcher = MediaWatcher::start(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
            println!("start returned in {:?}", started_at.elapsed());
            std::thread::sleep(Duration::from_secs(1));
            let read_at = Instant::now();
            let now_playing = watcher.now_playing();
            println!("now_playing returned in {:?}", read_at.elapsed());
            println!("changes seen: {}", changes.load(Ordering::SeqCst));
            match &now_playing {
                None => println!("nothing is playing"),
                Some(song) => println!(
                    "title of {} chars, app name of {} chars, playing: {}, position: {:?}, duration: {:?}, controls: {}/{}/{}, artwork: {:?}",
                    song.title.chars().count(),
                    song.app_name.chars().count(),
                    song.playing,
                    song.position,
                    song.duration,
                    song.can_toggle,
                    song.can_previous,
                    song.can_next,
                    song.artwork
                        .as_ref()
                        .map(|artwork| (artwork.width(), artwork.height())),
                ),
            }
            println!(
                "private bytes grew by {} KiB",
                private_bytes().saturating_sub(before) / 1024
            );
            drop(watcher);
            // SAFETY: balances the RoInitialize call above on the same thread.
            unsafe { RoUninitialize() };
        })
        .join()
        .unwrap();
    }

    #[test]
    #[ignore = "pauses or resumes the media playing on this machine"]
    fn toggling_twice_restores_playback() {
        let watcher = MediaWatcher::start(|| {}).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let Some(before) = watcher.now_playing() else {
            return;
        };
        watcher.send(MediaCommand::TogglePlayPause);
        std::thread::sleep(Duration::from_secs(1));
        let toggled = watcher.now_playing().map(|song| song.playing);
        watcher.send(MediaCommand::TogglePlayPause);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(toggled, Some(!before.playing));
        assert_eq!(
            watcher.now_playing().map(|song| song.playing),
            Some(before.playing)
        );
    }
}
