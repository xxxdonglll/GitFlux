//! Stream Windows directory records. Any ambiguous record aborts the fast scan.
use std::{
    fs::OpenOptions,
    mem::offset_of,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
};
use windows_sys::Win32::{
    Foundation::ERROR_NO_MORE_FILES,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_FULL_DIR_INFO as Info, FILE_LIST_DIRECTORY,
        FileFullDirectoryInfo, GetFileInformationByHandleEx,
    },
};

pub(super) struct Entry {
    pub directory: bool,
    pub created: u64,
    pub modified: u64,
    pub size: u64,
}
pub(super) struct Reader<'a> {
    root: &'a Path,
    // FileFullDirectoryInfo skips the short name and file ID. Neither is
    // compared with the Git index, and both enlarge each directory record.
    buffer: Vec<u64>,
    name: String,
}
impl<'a> Reader<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            buffer: vec![0; 8192],
            name: String::with_capacity(256),
        }
    }

    pub fn walk(
        &mut self,
        prefix: &str,
        mut visit: impl FnMut(&str, Entry) -> Option<bool>,
    ) -> Option<()> {
        let path = self.root.join(prefix);
        let file = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .ok()?;
        if file.metadata().ok()?.file_attributes()
            & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)
            != FILE_ATTRIBUTE_DIRECTORY
        {
            return None;
        }
        loop {
            let bytes = std::mem::size_of_val(self.buffer.as_slice());
            // SAFETY: file owns this handle; the initialized buffer is writable,
            // 8-byte aligned and stays alive for the synchronous system call.
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    file.as_raw_handle(),
                    FileFullDirectoryInfo,
                    self.buffer.as_mut_ptr().cast(),
                    bytes as u32,
                )
            };
            if ok == 0 {
                return (std::io::Error::last_os_error().raw_os_error()
                    == Some(ERROR_NO_MORE_FILES as i32))
                .then_some(());
            }
            // SAFETY: u64 has no padding, the slice only borrows initialized bytes.
            let data =
                unsafe { std::slice::from_raw_parts(self.buffer.as_ptr().cast::<u8>(), bytes) };
            if !records(data, &mut self.name, &mut visit)? {
                return Some(());
            }
        }
    }
}

fn records(
    mut data: &[u8],
    name: &mut String,
    visit: &mut impl FnMut(&str, Entry) -> Option<bool>,
) -> Option<bool> {
    const START: usize = offset_of!(Info, FileName);
    loop {
        let read32 = |i| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?));
        let read64 = |i| Some(u64::from_le_bytes(data.get(i..i + 8)?.try_into().ok()?));
        let next = read32(offset_of!(Info, NextEntryOffset))? as usize;
        let attrs = read32(offset_of!(Info, FileAttributes))?;
        let len = read32(offset_of!(Info, FileNameLength))? as usize;
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || len == 0
            || len > 510
            || !len.is_multiple_of(2)
            || (next != 0 && (!next.is_multiple_of(8) || next < START + len))
        {
            return None;
        }
        let raw = data.get(START..START + len)?;
        name.clear();
        for ch in char::decode_utf16(
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes([b[0], b[1]])),
        ) {
            name.push(ch.ok()?);
        }
        if !matches!(name.as_str(), "." | "..")
            && !visit(
                name,
                Entry {
                    directory: attrs & FILE_ATTRIBUTE_DIRECTORY != 0,
                    created: read64(offset_of!(Info, CreationTime))?,
                    modified: read64(offset_of!(Info, LastWriteTime))?,
                    size: read64(offset_of!(Info, EndOfFile))?,
                },
            )?
        {
            return Some(false);
        }
        if next == 0 {
            return Some(true);
        }
        data = data.get(next..)?;
    }
}

#[test]
fn malformed_records_fall_back() {
    let mut name = String::new();
    let mut bad = [0u8; 160];
    for len in [0u32, 1, 512, 2] {
        let i = offset_of!(Info, FileNameLength);
        bad[i..i + 4].copy_from_slice(&len.to_le_bytes());
        bad[..4].copy_from_slice(&8u32.to_le_bytes());
        assert!(records(&bad, &mut name, &mut |_, _| panic!()).is_none());
    }
}
