use std::path::{Component, Path, PathBuf};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Search::{
    DBACCESSOR_ROWDATA, DBBINDING, DBMEMOWNER_CLIENTOWNED, DBPARAMIO_NOTPARAM, DBPART_STATUS,
    DBPART_VALUE, DBSTATUS_S_OK, DBTYPE_WSTR, HACCESSOR, IAccessor, ICommandText, IDBCreateCommand,
    IDBCreateSession, IDBInitialize, IDataInitialize, IRowset, MSDAINITIALIZE,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface, Result, w};

use crate::app_search::starts_with;

const DEFAULT_DIALECT: GUID = GUID::from_u128(0xc8b5_21fb_5cf3_11ce_ade5_00aa_0044_773d);
const LONGEST_PATH: usize = 1024;
const MOST_COMPARED: usize = 100;
const FOLDERS_NEARBY: usize = 4;

#[repr(C)]
struct PathRow {
    status: u32,
    path: [u16; LONGEST_PATH],
}

/// Asks the index that Windows already keeps, so nothing is read from the disk here.
pub(crate) fn find(text: &str, most: usize) -> Result<Vec<PathBuf>> {
    let newest_first =
        query_for(text, MOST_COMPARED).map_or(Ok(Vec::new()), |query| run(&query))?;
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let mut files = likely_first(newest_first, text, home.as_deref());
    files.truncate(most);
    Ok(files)
}

/// Programs keep thousands of files of their own, which would hide the ones of the user.
fn likely_first(mut files: Vec<PathBuf>, text: &str, home: Option<&Path>) -> Vec<PathBuf> {
    files.sort_by_cached_key(|file| {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        (!is_nearby(file, home), !starts_with(&name, text))
    });
    files
}

fn is_nearby(file: &Path, home: Option<&Path>) -> bool {
    let Some(inside) = home.and_then(|home| file.strip_prefix(home).ok()) else {
        return false;
    };
    let mut folders = inside.components().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_string_lossy()),
        _ => None,
    });
    inside.components().count() <= FOLDERS_NEARBY
        && !folders.any(|folder| folder == "AppData" || folder.starts_with('.'))
}

/// Only letters and digits reach the query, so nothing the user writes can change it.
fn query_for(text: &str, most: usize) -> Option<String> {
    let words: Vec<String> = text
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("CONTAINS(System.FileName, '\"{word}*\"')"))
        .collect();
    (!words.is_empty()).then(|| {
        format!(
            "SELECT TOP {most} System.ItemUrl FROM SystemIndex WHERE scope='file:' \
             AND System.ItemType <> '.lnk' AND {} ORDER BY System.DateModified DESC",
            words.join(" AND ")
        )
    })
}

fn run(query: &str) -> Result<Vec<PathBuf>> {
    let rows = open_rows(query)?;
    let accessor: IAccessor = rows.cast()?;
    let binding = path_binding();
    let mut handle = HACCESSOR::default();
    // SAFETY: `binding` describes one column inside a `PathRow`, whose size is passed.
    unsafe {
        accessor.CreateAccessor(
            DBACCESSOR_ROWDATA.0.cast_unsigned(),
            1,
            &raw const binding,
            size_of::<PathRow>(),
            &raw mut handle,
            None,
        )
    }?;
    let mut paths = Vec::new();
    while let Some(row) = next_row(&rows) {
        paths.extend(path_in(&rows, row, handle));
        // SAFETY: `row` was given by this rowset and is not used afterwards.
        let _released = unsafe {
            rows.ReleaseRows(
                1,
                &raw const row,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
    }
    // SAFETY: `handle` was created above and is not used afterwards.
    let _released = unsafe { accessor.ReleaseAccessor(handle, None) };
    Ok(paths)
}

fn open_rows(query: &str) -> Result<IRowset> {
    // SAFETY: COM is initialized on this thread and the class is the one of the interface.
    let starter: IDataInitialize =
        unsafe { CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER) }?;
    let mut source: Option<IUnknown> = None;
    // SAFETY: the texts are static and `source` receives an object of the type asked for.
    unsafe {
        starter.GetDataSource(
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER.0,
            w!("provider=Search.CollatorDSO.1;EXTENDED PROPERTIES=\"Application=Windows\""),
            &IDBInitialize::IID,
            &raw mut source,
        )
    }?;
    let source: IDBInitialize = source.ok_or_else(windows::core::Error::empty)?.cast()?;
    // SAFETY: `source` is a live data source that nobody has opened yet.
    unsafe { source.Initialize() }?;
    let sessions: IDBCreateSession = source.cast()?;
    // SAFETY: the data source is open and the interface asked for is the one it is cast to.
    let session = unsafe { sessions.CreateSession(None::<&IUnknown>, &IDBCreateCommand::IID) }?;
    let commands: IDBCreateCommand = session.cast()?;
    // SAFETY: `commands` is a live session.
    let command = unsafe { commands.CreateCommand(None::<&IUnknown>, &ICommandText::IID) }?;
    let command: ICommandText = command.cast()?;
    // SAFETY: the dialect is a constant and the query outlives the call.
    unsafe { command.SetCommandText(&DEFAULT_DIALECT, &HSTRING::from(query)) }?;
    let mut rows: Option<IUnknown> = None;
    // SAFETY: `rows` receives an object of the type asked for; there are no parameters.
    unsafe {
        command.Execute(
            None::<&IUnknown>,
            &IRowset::IID,
            None,
            None,
            Some(&raw mut rows),
        )
    }?;
    rows.ok_or_else(windows::core::Error::empty)?.cast()
}

fn path_binding() -> DBBINDING {
    DBBINDING {
        iOrdinal: 1,
        obValue: std::mem::offset_of!(PathRow, path),
        obStatus: std::mem::offset_of!(PathRow, status),
        dwPart: (DBPART_VALUE.0 | DBPART_STATUS.0).cast_unsigned(),
        dwMemOwner: DBMEMOWNER_CLIENTOWNED.0.cast_unsigned(),
        eParamIO: DBPARAMIO_NOTPARAM.0.cast_unsigned(),
        cbMaxLen: LONGEST_PATH * size_of::<u16>(),
        wType: u16::try_from(DBTYPE_WSTR.0).unwrap_or_default(),
        ..DBBINDING::default()
    }
}

fn next_row(rows: &IRowset) -> Option<usize> {
    let mut row = 0;
    let mut slots = [&raw mut row];
    let mut obtained = 0;
    // SAFETY: there is room for the one row asked for and both out pointers are valid.
    unsafe { rows.GetNextRows(0, 0, &raw mut obtained, &mut slots) }.ok()?;
    (obtained == 1).then_some(row)
}

fn path_in(rows: &IRowset, row: usize, accessor: HACCESSOR) -> Option<PathBuf> {
    let mut found = PathRow {
        status: 0,
        path: [0; LONGEST_PATH],
    };
    // SAFETY: the accessor was made for a `PathRow` and `row` belongs to this rowset.
    unsafe { rows.GetData(row, accessor, (&raw mut found).cast()) }.ok()?;
    let length = found.path.iter().position(|&unit| unit == 0)?;
    (found.status == DBSTATUS_S_OK.0.cast_unsigned() && length > 0)
        .then(|| String::from_utf16_lossy(&found.path[..length]))
        .and_then(|address| path_from(&address))
}

/// The index also has the path as Windows shows it, with translated names that lead nowhere.
fn path_from(address: &str) -> Option<PathBuf> {
    let path = address.strip_prefix("file:")?;
    Some(PathBuf::from(path.replace('/', r"\")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_looked_for_by_its_start() {
        let query = query_for("  kitchen bud", 6).expect("two words");
        assert!(query.starts_with("SELECT TOP 6 System.ItemUrl FROM SystemIndex"));
        assert!(query.contains(
            "CONTAINS(System.FileName, '\"kitchen*\"') AND CONTAINS(System.FileName, '\"bud*\"')"
        ));
    }

    #[test]
    fn the_address_in_the_index_becomes_the_path_on_disk() {
        assert_eq!(
            path_from("file:C:/Users/ana/Downloads/plan 50%.pdf"),
            Some(PathBuf::from(r"C:\Users\ana\Downloads\plan 50%.pdf"))
        );
        assert_eq!(path_from("mapi:inbox"), None);
    }

    #[test]
    fn the_files_of_the_user_come_before_the_ones_of_programs() {
        let paths = [
            r"C:\Users\ana\AppData\plan.log",
            r"C:\Program Files\Tool\plan.txt",
            r"C:\Users\ana\.tool\plan.txt",
            r"C:\Users\ana\Documents\old plan.docx",
            r"C:\Users\ana\Projects\app\node_modules\tool\plan.js",
            r"C:\Users\ana\Downloads\Plan de casa.pdf",
        ];
        let sorted = likely_first(
            paths.map(PathBuf::from).to_vec(),
            "plan",
            Some(Path::new(r"C:\Users\ana")),
        );
        let expected = [5, 3, 0, 1, 2, 4].map(|index| PathBuf::from(paths[index]));
        assert_eq!(sorted, expected);
    }

    #[test]
    fn quotes_and_signs_never_reach_the_query() {
        let query = query_for("it's\"; DROP *", 6).expect("words");
        for word in ["it", "s", "DROP"] {
            assert!(query.contains(&format!("'\"{word}*\"'")), "{word}");
        }
        assert_eq!(query_for("'\"*;", 6), None);
        assert_eq!(query_for("   ", 6), None);
    }
}
