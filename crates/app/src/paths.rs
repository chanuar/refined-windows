use std::io;
use std::path::PathBuf;

const FOLDER_NAME: &str = "Refined Windows";

pub(crate) fn data_folder() -> io::Result<PathBuf> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))?;
    let folder = PathBuf::from(local_app_data).join(FOLDER_NAME);
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}
