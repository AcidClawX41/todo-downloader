#[cfg(windows)]
use std::{fs::File, mem::size_of, os::windows::io::AsRawHandle};
#[cfg(windows)]
use windows::Win32::{
    Foundation::{ERROR_MORE_DATA, HANDLE},
    System::{
        IO::DeviceIoControl,
        Ioctl::{
            FILE_ALLOCATED_RANGE_BUFFER, FILE_SET_SPARSE_BUFFER, FSCTL_QUERY_ALLOCATED_RANGES,
            FSCTL_SET_SPARSE,
        },
    },
};

#[cfg(windows)]
pub fn mark_file_sparse(f: &File) -> bool {
    let handle = HANDLE(f.as_raw_handle());

    unsafe { DeviceIoControl(handle, FSCTL_SET_SPARSE, None, 0, None, 0, None, None).is_ok() }
}

/// Todo Downloader: quita la marca a un archivo ya entero. Windows solo lo da por
/// bueno si no queda ningún hueco, así que se mira antes; con huecos, se deja.
#[cfg(windows)]
#[allow(clippy::cast_possible_truncation)]
pub fn unmark_file_sparse(f: &File) -> bool {
    if !fully_allocated(f).unwrap_or(false) {
        return false;
    }
    let no = FILE_SET_SPARSE_BUFFER {
        SetSparse: false.into(),
    };
    unsafe {
        DeviceIoControl(
            HANDLE(f.as_raw_handle()),
            FSCTL_SET_SPARSE,
            Some(std::ptr::from_ref(&no).cast()),
            size_of::<FILE_SET_SPARSE_BUFFER>() as u32,
            None,
            0,
            None,
            None,
        )
        .is_ok()
    }
}

#[cfg(windows)]
#[allow(clippy::cast_possible_truncation)]
fn fully_allocated(f: &File) -> std::io::Result<bool> {
    let len = i64::try_from(f.metadata()?.len()).map_err(std::io::Error::other)?;
    let mut upto = 0i64;
    while upto < len {
        let ask = FILE_ALLOCATED_RANGE_BUFFER {
            FileOffset: upto,
            Length: len - upto,
        };
        let mut got = [FILE_ALLOCATED_RANGE_BUFFER::default(); 64];
        let mut bytes = 0u32;
        let r = unsafe {
            DeviceIoControl(
                HANDLE(f.as_raw_handle()),
                FSCTL_QUERY_ALLOCATED_RANGES,
                Some(std::ptr::from_ref(&ask).cast()),
                size_of::<FILE_ALLOCATED_RANGE_BUFFER>() as u32,
                Some(got.as_mut_ptr().cast()),
                size_of_val(&got) as u32,
                Some(&mut bytes),
                None,
            )
        };
        if let Err(e) = r
            && e.code() != ERROR_MORE_DATA.to_hresult()
        {
            return Err(std::io::Error::other(e));
        }
        let before = upto;
        for g in &got[..bytes as usize / size_of::<FILE_ALLOCATED_RANGE_BUFFER>()] {
            if g.FileOffset > upto {
                return Ok(false);
            }
            upto = upto.max(g.FileOffset + g.Length);
        }
        if upto == before {
            return Ok(false);
        }
    }
    Ok(true)
}
