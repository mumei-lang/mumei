use std::{fs, io::Read, path::Path};

pub(super) const MISSING_COMPONENT: &str = "missing component";

pub(super) fn read_regular(path: &Path, limit: u64) -> Result<Vec<u8>, &'static str> {
    let metadata = fs::symlink_metadata(path).map_err(|_| MISSING_COMPONENT)?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err("unsupported component type or size");
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| "cannot open component")?;
    if !file
        .metadata()
        .map_err(|_| "cannot inspect component")?
        .is_file()
    {
        return Err("component is not a regular file");
    }
    read_bounded(file, limit)
}

#[cfg(unix)]
pub(super) fn read_regular_no_symlinks(path: &Path, limit: u64) -> Result<Vec<u8>, &'static str> {
    let parent = path.parent().ok_or(MISSING_COMPONENT)?;
    let name = path.file_name().ok_or(MISSING_COMPONENT)?;
    let directory = open_directory_no_symlinks(parent)?;
    read_member(&directory, name, limit)
}

#[cfg(unix)]
fn component_name(value: &std::ffi::OsStr) -> Result<std::ffi::CString, &'static str> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(value.as_bytes()).map_err(|_| "invalid component name")
}

#[cfg(unix)]
fn open_at(parent: &fs::File, name: &std::ffi::CStr, flags: libc::c_int) -> Option<fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    // The directory descriptor and C string stay live for the syscall.
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    // openat returns a new owned descriptor on success.
    (fd >= 0).then(|| unsafe { fs::File::from_raw_fd(fd) })
}

#[cfg(unix)]
fn open_directory_no_symlinks(path: &Path) -> Result<fs::File, &'static str> {
    let mut directory = fs::File::open(if path.is_absolute() { "/" } else { "." })
        .map_err(|_| MISSING_COMPONENT)?;
    for component in path.components() {
        if component == std::path::Component::RootDir {
            continue;
        }
        directory = open_at(
            &directory,
            &component_name(component.as_os_str())?,
            libc::O_DIRECTORY,
        )
        .ok_or("unsupported parent directory")?;
    }
    Ok(directory)
}

#[cfg(unix)]
fn read_member(
    directory: &fs::File,
    name: &std::ffi::OsStr,
    limit: u64,
) -> Result<Vec<u8>, &'static str> {
    use std::os::fd::AsRawFd;
    let file_name = component_name(name)?;
    let mut metadata = std::mem::MaybeUninit::<libc::stat>::uninit();
    // fstatat initializes the output only on success.
    if unsafe {
        libc::fstatat(
            directory.as_raw_fd(),
            file_name.as_ptr(),
            metadata.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(MISSING_COMPONENT);
    }
    let metadata = unsafe { metadata.assume_init() };
    if metadata.st_mode & libc::S_IFMT != libc::S_IFREG || metadata.st_size as u64 > limit {
        return Err("unsupported component type or size");
    }
    let file = open_at(directory, &file_name, libc::O_NONBLOCK | libc::O_NOCTTY)
        .ok_or("cannot open component")?;
    let metadata = file.metadata().map_err(|_| "cannot inspect component")?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err("unsupported component type or size");
    }
    read_bounded(file, limit)
}

/// Read a directory whose entries are exactly `members`, each at most its limit.
pub(super) fn read_closed_directory<const N: usize>(
    path: &Path,
    members: &[(&str, usize); N],
) -> Result<[Vec<u8>; N], &'static str> {
    #[cfg(unix)]
    let directory = open_directory_no_symlinks(path)?;
    #[cfg(not(unix))]
    if !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir()) {
        return Err("unsupported directory");
    }

    let mut count = 0;
    for entry in fs::read_dir(path).map_err(|_| "cannot list directory")? {
        let name = entry.map_err(|_| "cannot list directory")?.file_name();
        count += 1;
        if count > N || !members.iter().any(|(member, _)| name == *member) {
            return Err("directory contains an unexpected member");
        }
    }
    if count != N {
        return Err(MISSING_COMPONENT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // The listing is by path, the reads are by descriptor; both must name
        // the same directory.
        let listed = fs::symlink_metadata(path).map_err(|_| "cannot inspect directory")?;
        let opened = directory
            .metadata()
            .map_err(|_| "cannot inspect directory")?;
        if (listed.dev(), listed.ino()) != (opened.dev(), opened.ino()) {
            return Err("directory changed while reading");
        }
    }

    let mut contents = [const { Vec::new() }; N];
    for (bytes, (name, limit)) in contents.iter_mut().zip(members) {
        #[cfg(unix)]
        let member = read_member(&directory, std::ffi::OsStr::new(name), *limit as u64);
        #[cfg(not(unix))]
        let member = read_regular_no_symlinks(&path.join(name), *limit as u64);
        *bytes = member?;
    }
    Ok(contents)
}

#[cfg(not(unix))]
pub(super) fn read_regular_no_symlinks(path: &Path, limit: u64) -> Result<Vec<u8>, &'static str> {
    let mut parents = path.ancestors().skip(1).collect::<Vec<_>>();
    parents.reverse();
    for parent in parents
        .into_iter()
        .filter(|path| !path.as_os_str().is_empty())
    {
        let metadata = fs::symlink_metadata(parent).map_err(|_| MISSING_COMPONENT)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err("unsupported parent directory");
        }
    }
    read_regular(path, limit)
}

pub(super) fn read_bounded(reader: impl Read, limit: u64) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    reader
        .take(limit.checked_add(1).ok_or("invalid component size limit")?)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read component")?;
    if bytes.len() as u64 > limit {
        return Err("component too large");
    }
    Ok(bytes)
}

#[cfg(any(unix, windows))]
pub(super) fn read_stdin(limit: u64) -> Result<Vec<u8>, &'static str> {
    let stdin = std::io::stdin().lock();
    #[cfg(unix)]
    let handle = {
        use std::os::fd::AsFd;
        stdin.as_fd().try_clone_to_owned()
    };
    #[cfg(windows)]
    let handle = {
        use std::os::windows::io::AsHandle;
        stdin.as_handle().try_clone_to_owned()
    };
    // StdinLock is buffered; a duplicate OS handle keeps the read bound physical.
    let file = fs::File::from(handle.map_err(|_| "cannot open standard input")?);
    read_bounded(file, limit)
}

#[cfg(not(any(unix, windows)))]
pub(super) fn read_stdin(_: u64) -> Result<Vec<u8>, &'static str> {
    Err("standard input unsupported on this platform")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

    #[test]
    fn bounded_reader_stops_at_one_extra_byte_without_draining() {
        for limit in [0, 1, 65_536] {
            for size in [0, limit, limit + 1, limit + 2] {
                let mut reader = Cursor::new(vec![b' '; size as usize]);
                let result = read_bounded(&mut reader, limit);
                if size <= limit {
                    assert_eq!(result.unwrap().len() as u64, size);
                } else {
                    assert_eq!(result.unwrap_err(), "component too large");
                }
                assert_eq!(reader.position(), size.min(limit + 1));
            }
        }
        let mut reader = Cursor::new(b"FAKE_PRIVATE_BYTES");
        assert_eq!(
            read_bounded(&mut reader, u64::MAX).unwrap_err(),
            "invalid component size limit"
        );
        assert_eq!(reader.position(), 0);
    }

    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("FAKE_PRIVATE_READER_ERROR"))
        }
    }

    #[test]
    fn bounded_reader_never_exposes_io_error_details() {
        assert_eq!(
            read_bounded(FailingReader, 65_536).unwrap_err(),
            "cannot read component"
        );
        let mut partial = Cursor::new(b"FAKE_PRIVATE_BYTES").chain(FailingReader);
        assert_eq!(
            read_bounded(&mut partial, 65_536).unwrap_err(),
            "cannot read component"
        );
    }
}
