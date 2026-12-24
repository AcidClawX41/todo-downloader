use std::{
    fs::File,
    io::IoSlice,
    ops::{Deref, DerefMut},
    path::PathBuf,
};

use anyhow::Context;
use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::Error;

pub trait OurFileExt {
    fn pwrite_all_vectored(&self, offset: u64, bufs: [IoSlice<'_>; 2]) -> anyhow::Result<usize>;
    fn pread_exact(&self, offset: u64, buf: &mut [u8]) -> anyhow::Result<()>;
    fn pwrite_all(&self, offset: u64, buf: &[u8]) -> anyhow::Result<()>;
}

impl OurFileExt for File {
    #[cfg(unix)]
    fn pwrite_all_vectored(&self, offset: u64, bufs: [IoSlice<'_>; 2]) -> anyhow::Result<usize> {
        // off_t is 32 bits on 32-bit Android (and on 32-bit Linux built without
        // _FILE_OFFSET_BITS=64), so pwritev cannot address anything past 2 GiB there.
        // pwrite_all goes through pwrite64 and takes the u64 as is, so past that point
        // write the two buffers one after the other instead.
        match nix::libc::off_t::try_from(offset) {
            Ok(at) => {
                let n = nix::sys::uio::pwritev(self, &bufs, at).context("error calling pwritev")?;
                // Todo Downloader: con el disco casi lleno escribe solo una parte y no
                // da error. Lo que falta se escribe aparte, y ahí sí lo da.
                let (first, second) = (&bufs[0][..], &bufs[1][..]);
                let total = first.len() + second.len();
                if n < total {
                    if n < first.len() {
                        self.pwrite_all(offset + n as u64, &first[n..])?;
                    }
                    let done = n.saturating_sub(first.len());
                    let from = offset + (first.len() + done) as u64;
                    self.pwrite_all(from, &second[done..])?;
                }
                Ok(total)
            }
            Err(_) => pwrite_all_unvectored(self, offset, bufs),
        }
    }

    #[cfg(not(unix))]
    fn pwrite_all_vectored(&self, offset: u64, bufs: [IoSlice<'_>; 2]) -> anyhow::Result<usize> {
        match (bufs[0].len(), bufs[1].len()) {
            (len, 0) if len > 0 => {
                self.pwrite_all(offset, &bufs[0])?;
                Ok(len)
            }
            (0, len) if len > 0 => {
                self.pwrite_all(offset, &bufs[1])?;
                Ok(len)
            }
            (0, 0) => Ok(0),
            (l0, l1) => {
                // concatenate the buffers in memory so that we issue one write call instead of 2
                // assumes the message is <= CHUNK_SIZE
                use librqbit_core::constants::CHUNK_SIZE;
                let mut buf = [0u8; CHUNK_SIZE as usize];

                buf.get_mut(..l0)
                    .context("buf too small")?
                    .copy_from_slice(&bufs[0]);
                buf.get_mut(l0..l0 + l1)
                    .context("buf too small")?
                    .copy_from_slice(&bufs[1]);
                self.pwrite_all(offset, &buf[..l0 + l1])?;
                Ok(l0 + l1)
            }
        }
    }

    #[cfg(unix)]
    fn pread_exact(&self, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        use std::os::unix::fs::FileExt;

        Ok(self.read_exact_at(buf, offset)?)
    }

    #[cfg(windows)]
    fn pread_exact(&self, mut offset: u64, mut buf: &mut [u8]) -> anyhow::Result<()> {
        use std::os::windows::fs::FileExt;
        while !buf.is_empty() {
            let n = self.seek_read(buf, offset)?;
            if n == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof").into());
            }
            offset += n as u64;
            buf = &mut buf[n..];
        }
        Ok(())
    }

    #[cfg(not(any(windows, unix)))]
    fn pread_exact(&self, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        anyhow::bail!("pread_exact not implemented for your platform")
    }

    #[cfg(unix)]
    fn pwrite_all(&self, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        use std::os::unix::fs::FileExt;
        Ok(self.write_all_at(buf, offset)?)
    }

    #[cfg(windows)]
    fn pwrite_all(&self, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        use std::os::windows::fs::FileExt;

        let mut remaining = buf.len();
        let mut buf = buf;
        let mut offset = offset;
        while remaining > 0 {
            let written = self.seek_write(&buf[..remaining], offset)?;
            remaining -= written;
            offset += written as u64;
            buf = &buf[written..];
        }
        Ok(())
    }

    #[cfg(not(any(windows, unix)))]
    fn pwrite_all(&self, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        anyhow::bail!("pwrite_all not implemented for your platform")
    }
}

/// What pwrite_all_vectored() falls back to when the offset does not fit the platform's
/// pwritev: the same bytes, in two plain positional writes.
#[cfg(unix)]
fn pwrite_all_unvectored(
    file: &File,
    mut offset: u64,
    bufs: [IoSlice<'_>; 2],
) -> anyhow::Result<usize> {
    for buf in &bufs {
        file.pwrite_all(offset, buf)?;
        offset += buf.len() as u64;
    }
    Ok(bufs[0].len() + bufs[1].len())
}

#[derive(Default, Debug)]
struct OpenedFileLocked {
    path: PathBuf,
    fd: Option<File>,
    writable: bool,
    #[cfg(windows)]
    tried_marking_sparse: bool,
}

impl OpenedFileLocked {
    fn ready_for_writing(&self) -> bool {
        #[cfg(windows)]
        if !self.tried_marking_sparse {
            return false;
        }
        self.fd.is_some() && self.writable
    }

    fn reopen(&mut self, write: bool) -> anyhow::Result<()> {
        if self.fd.is_some() && (self.writable || !write) {
            return Ok(());
        }
        // Sin ruta es uno de relleno, o ya se lo ha llevado take_clone().
        if self.path.as_os_str().is_empty() {
            return Err(Error::FsFileIsNone.into());
        }
        let f = open_shared(&self.path, write)
            .with_context(|| format!("error reopening {:?}", self.path))?;
        self.fd = Some(f);
        self.writable = write;
        Ok(())
    }
}

impl Deref for OpenedFileLocked {
    type Target = Option<File>;

    fn deref(&self) -> &Self::Target {
        &self.fd
    }
}

impl DerefMut for OpenedFileLocked {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.fd
    }
}

#[derive(Debug)]
pub(crate) struct OpenedFile {
    file: RwLock<OpenedFileLocked>,
}

impl OpenedFile {
    pub fn new(path: PathBuf, f: File) -> Self {
        Self {
            file: RwLock::new(OpenedFileLocked {
                path,
                fd: Some(f),
                writable: true,
                #[cfg(windows)]
                tried_marking_sparse: false,
            }),
        }
    }

    pub fn new_dummy() -> Self {
        Self {
            file: RwLock::new(Default::default()),
        }
    }

    pub fn take_clone(&self) -> anyhow::Result<Self> {
        let f = std::mem::take(&mut *self.file.write());
        Ok(Self {
            file: RwLock::new(f),
        })
    }

    /// Para leer. Todo Downloader: si estaba suelto, se vuelve a abrir.
    pub fn lock_read(&self) -> anyhow::Result<impl Deref<Target = File>> {
        {
            let g = self.file.read();
            if g.fd.is_some() {
                return RwLockReadGuard::try_map(g, |f| f.fd.as_ref())
                    .ok()
                    .context(Error::FsFileIsNone);
            }
        }
        let mut g = self.file.write();
        g.reopen(false)?;
        RwLockReadGuard::try_map(RwLockWriteGuard::downgrade(g), |f| f.fd.as_ref())
            .ok()
            .context(Error::FsFileIsNone)
    }

    #[allow(dead_code)]
    pub fn lock_write(&self) -> crate::Result<impl DerefMut<Target = File>> {
        RwLockWriteGuard::try_map(self.file.write(), |f| f.as_mut())
            .ok()
            .ok_or(Error::FsFileIsNone)
    }

    /// Para escribir. Todo Downloader: si estaba suelto o solo para leer, se
    /// vuelve a abrir. En Windows además se marca, para que los huecos no ocupen.
    pub fn lock_for_writing(&self) -> anyhow::Result<impl Deref<Target = File>> {
        {
            let g = self.file.read();
            if g.ready_for_writing() {
                return RwLockReadGuard::try_map(g, |f| f.fd.as_ref())
                    .ok()
                    .context(Error::FsFileIsNone);
            }
        }
        let mut g = self.file.write();
        g.reopen(true)?;
        #[cfg(windows)]
        if !g.tried_marking_sparse {
            g.tried_marking_sparse = true;
            let f = g.fd.as_ref().ok_or(Error::FsFileIsNone)?;
            let marked = super::sparse::mark_file_sparse(f);
            tracing::debug!(path=?g.path, marked, "marking sparse");
        }
        RwLockReadGuard::try_map(RwLockWriteGuard::downgrade(g), |f| f.fd.as_ref())
            .ok()
            .context(Error::FsFileIsNone)
    }

    /// Todo Downloader: el archivo está entero. Abierto para escribir, en Windows
    /// no lo podía abrir ningún otro programa mientras se compartía.
    pub fn completed(&self) -> anyhow::Result<()> {
        let path = {
            let g = self.file.read();
            if g.fd.is_none() || !g.writable {
                return Ok(());
            }
            #[cfg(windows)]
            if let Some(f) = g.fd.as_ref() {
                let unmarked = super::sparse::unmark_file_sparse(f);
                tracing::debug!(path=?g.path, unmarked, "file completed");
            }
            g.path.clone()
        };
        let new = open_shared(&path, false)?;
        let mut g = self.file.write();
        // Mientras tanto se puede haber soltado.
        let old = if g.fd.is_some() {
            g.writable = false;
            g.fd.replace(new)
        } else {
            None
        };
        drop(g);
        // Cerrar puede tardar si lo mira un antivirus: ya sin nadie esperando.
        drop(old);
        Ok(())
    }

    /// Todo Downloader: cierra el archivo hasta que haga falta otra vez.
    pub fn release(&self) {
        let mut g = self.file.write();
        let old = g.fd.take();
        g.writable = false;
        drop(g);
        drop(old);
    }
}

/// Todo Downloader: abre un archivo que ya existe. En Windows, sin permitir que lo
/// borren mientras está abierto: el Explorador lo quitaba de la vista, el espacio
/// seguía ocupado y se seguía bajando a un archivo sin nombre.
pub(crate) fn open_shared(path: &std::path::Path, write: bool) -> std::io::Result<File> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true).write(write);
    share(&mut o);
    o.open(path)
}

pub(crate) fn share(_o: &mut std::fs::OpenOptions) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_WRITE: u32 = 2;
        _o.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{IoSlice, Read};

    use librqbit_core::constants::CHUNK_SIZE;
    use peer_binary_protocol::DoubleBufHelper;
    use tempfile::TempDir;

    use crate::storage::filesystem::opened_file::OurFileExt;

    // Writes every split of a random buffer at `offset` with `write`, and checks the file
    // holds exactly those bytes there.
    fn check_pwrite_all_vectored(
        name: &str,
        offset: u64,
        write: impl Fn(&std::fs::File, u64, [IoSlice<'_>; 2]) -> anyhow::Result<usize>,
    ) {
        use std::io::Seek;

        let td = TempDir::with_prefix(name).unwrap();
        let mut tmp_buf = [0u8; CHUNK_SIZE as usize];
        for bufsize in [10000usize, CHUNK_SIZE as usize] {
            let mut buf = vec![0u8; bufsize];
            rand::fill(&mut buf[..]);
            for split_point in [0, bufsize / 2, bufsize] {
                let path = td.path().join(format!("file_{bufsize}_{split_point}"));
                let file = std::fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&path)
                    .unwrap();
                let (first, second) = buf.split_at(split_point);
                let bufs = DoubleBufHelper::new(first, second).as_ioslices(bufsize);
                assert_eq!(write(&file, offset, bufs).unwrap(), bufsize, "{path:?}");

                let mut file = std::fs::File::open(&path).unwrap();
                assert_eq!(
                    file.metadata().unwrap().len(),
                    offset + bufsize as u64,
                    "{path:?}"
                );
                file.seek(std::io::SeekFrom::Start(offset)).unwrap();
                file.read_exact(&mut tmp_buf[..bufsize]).unwrap();
                assert_eq!(&tmp_buf[..bufsize], buf);
            }
        }
    }

    #[test]
    fn released_and_completed_files_reopen_when_needed() {
        let td = TempDir::with_prefix("reopen").unwrap();
        let path = td.path().join("f");
        std::fs::write(&path, b"hello").unwrap();
        let f = super::OpenedFile::new(path.clone(), super::open_shared(&path, true).unwrap());
        let state = |f: &super::OpenedFile| {
            let g = f.file.read();
            (g.fd.is_some(), g.writable)
        };
        let mut buf = [0u8; 5];

        f.completed().unwrap();
        assert_eq!(state(&f), (true, false));
        f.lock_read().unwrap().pread_exact(0, &mut buf).unwrap();
        assert_eq!(&buf, b"hello");

        f.lock_for_writing().unwrap().pwrite_all(0, b"H").unwrap();
        assert_eq!(state(&f), (true, true));

        f.release();
        assert_eq!(state(&f), (false, false));
        // Nada que hacer con uno suelto: no se vuelve a abrir.
        f.completed().unwrap();
        assert_eq!(state(&f), (false, false));
        f.lock_read().unwrap().pread_exact(0, &mut buf).unwrap();
        assert_eq!((&buf, state(&f)), (b"Hello", (true, false)));

        f.release();
        let taken = f.take_clone().unwrap();
        assert!(f.lock_read().is_err() && f.lock_for_writing().is_err());
        taken.lock_for_writing().unwrap().pwrite_all(4, b"0").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"Hell0");

        taken.release();
        std::fs::remove_file(&path).unwrap();
        assert!(taken.lock_read().is_err() && taken.lock_for_writing().is_err());
        assert!(super::OpenedFile::new_dummy().lock_read().is_err());
    }

    #[test]
    fn test_pwrite_all_vectored() {
        check_pwrite_all_vectored("test_pwrite_all_vectored", 0, |f, offset, bufs| {
            f.pwrite_all_vectored(offset, bufs)
        });
    }

    // 2 GiB is where a 32-bit off_t runs out. On a 64-bit host this still goes through
    // pwritev, so it cannot reproduce the 32-bit failure; on a 32-bit target the same
    // test takes the fallback.
    //
    // Unix only, and not because the code under test is: writing at this offset leaves a
    // 2 GiB hole, which is free where files are sparse by default and is not on NTFS,
    // where Windows zero-fills it -- six files of it, more than a CI runner has room or
    // time for. Windows takes the seek_write path below, whose offset is a u64 with no
    // such boundary, so there is nothing there for this test to find.
    #[cfg(unix)]
    #[test]
    fn test_pwrite_all_vectored_past_2gib() {
        check_pwrite_all_vectored(
            "test_pwrite_all_vectored_past_2gib",
            1u64 << 31,
            |f, offset, bufs| f.pwrite_all_vectored(offset, bufs),
        );
    }

    // The fallback itself, at an offset a 32-bit off_t cannot hold: the path a 32-bit
    // Android device takes for every write past 2 GiB into a file.
    #[cfg(unix)]
    #[test]
    fn test_pwrite_all_unvectored_past_2gib() {
        check_pwrite_all_vectored(
            "test_pwrite_all_unvectored_past_2gib",
            (1u64 << 31) + 12345,
            super::pwrite_all_unvectored,
        );
    }
}
