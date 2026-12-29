use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

use crate::Error;

fn beside(path: &Path) -> Result<&Path, Error> {
    path.parent()
        .ok_or_else(|| io::Error::other("the app has no folder").into())
}

fn writable(folder: &Path) -> impl Fn(io::Error) -> Error + '_ {
    move |error| match error.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            Error::NotWritable(folder.display().to_string())
        }
        _ => error.into(),
    }
}

/// Puts `update` in the place of the file that runs, such as an AppImage. The
/// one that runs goes on with the old one.
pub fn replace_file(update: &Path, app: &Path) -> Result<(), Error> {
    let folder = beside(app)?;
    let mut new = tempfile::Builder::new()
        .prefix(".librelog-update-")
        .tempfile_in(folder)
        .map_err(writable(folder))?;
    io::copy(&mut File::open(update)?, new.as_file_mut())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(app)?.permissions().mode() | 0o500;
        std::fs::set_permissions(new.path(), std::fs::Permissions::from_mode(mode))?;
    }
    new.as_file().sync_all()?;
    new.persist(app)
        .map_err(|error| writable(folder)(error.error))?;
    Ok(())
}

/// Puts the app inside of a `.app.tar.gz` in the place of the one that runs,
/// which comes back when that can't end.
pub fn replace_app(archive: &Path, app: &Path) -> Result<(), Error> {
    let folder = beside(app)?;
    let work = tempfile::Builder::new()
        .prefix(".librelog-update-")
        .tempdir_in(folder)
        .map_err(writable(folder))?;
    let unpacked = work.path().join("new");
    std::fs::create_dir(&unpacked)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?));
    archive.set_preserve_permissions(true);
    archive.unpack(&unpacked)?;
    let new = app_in(&unpacked)?;
    let old = work.path().join("old");
    std::fs::rename(app, &old).map_err(writable(folder))?;
    if let Err(error) = std::fs::rename(&new, app) {
        std::fs::rename(&old, app)?;
        return Err(writable(folder)(error));
    }
    Ok(())
}

fn app_in(folder: &Path) -> Result<PathBuf, Error> {
    let mut found = None;
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|end| end == "app")
            && path.join("Contents/Info.plist").is_file()
            && path.join("Contents/MacOS").is_dir()
        {
            found = Some(path);
        }
    }
    found.ok_or(Error::NoApp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(at: &Path, names: &[(&str, &str)]) {
        let file = flate2::write::GzEncoder::new(File::create(at).unwrap(), Default::default());
        let mut archive = tar::Builder::new(file);
        for (name, text) in names {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            header.set_mode(0o755);
            archive
                .append_data(&mut header, name, text.as_bytes())
                .unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap();
    }

    fn app(at: &Path) {
        std::fs::create_dir_all(at.join("Contents/MacOS")).unwrap();
        std::fs::write(at.join("Contents/MacOS/librelog"), "old").unwrap();
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<_> = entries
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_is_replaced_and_still_runs() {
        let folder = tempfile::tempdir().unwrap();
        let (app, update) = (folder.path().join("a.AppImage"), folder.path().join("u"));
        std::fs::write(&app, "old").unwrap();
        std::fs::write(&update, "new").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        replace_file(&update, &app).unwrap();
        assert_eq!(std::fs::read(&app).unwrap(), b"new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&app).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
        assert_eq!(names(folder.path()), ["a.AppImage", "u"]);
    }

    #[test]
    fn an_app_is_replaced_whole() {
        let folder = tempfile::tempdir().unwrap();
        let (installed, update) = (folder.path().join("L.app"), folder.path().join("u"));
        app(&installed);
        std::fs::write(installed.join("Contents/gone"), "").unwrap();
        packed(
            &update,
            &[
                ("Librelog.app/Contents/Info.plist", "<plist/>"),
                ("Librelog.app/Contents/MacOS/librelog", "new"),
            ],
        );
        replace_app(&update, &installed).unwrap();
        let program = std::fs::read(installed.join("Contents/MacOS/librelog"));
        assert_eq!(program.unwrap(), b"new");
        assert!(!installed.join("Contents/gone").exists());
        assert_eq!(names(folder.path()), ["L.app", "u"]);
    }

    #[test]
    fn what_is_not_an_app_replaces_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (installed, update) = (folder.path().join("L.app"), folder.path().join("u"));
        app(&installed);
        packed(&update, &[("Librelog.app/readme", "hi")]);
        assert!(matches!(
            replace_app(&update, &installed),
            Err(Error::NoApp)
        ));
        std::fs::write(&update, "cut short").unwrap();
        assert!(replace_app(&update, &installed).is_err());
        let program = std::fs::read(installed.join("Contents/MacOS/librelog"));
        assert_eq!(program.unwrap(), b"old");
        assert_eq!(names(folder.path()), ["L.app", "u"]);
    }
}
