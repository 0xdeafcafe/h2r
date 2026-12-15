//! The directory index: the file tree an indexed container carries, mapping
//! file names to chunk indices.
//!
//! The index is a mount point `FString`, a directory entry array (name,
//! first child, next sibling, first file), a file entry array (name, next
//! file, user data) and a string table. Directory entry 0 is a null root;
//! names are indices into the string table, and a file's user data is its
//! chunk's index in the toc's chunk list.

use crate::Error;

const NONE: u32 = u32::MAX;

fn string(bytes: &[u8], p: &mut usize) -> Result<String, Error> {
    if *p + 4 > bytes.len() {
        return Err(Error::Truncated("string length past the end"));
    }
    let len = i32::from_le_bytes(bytes[*p..*p + 4].try_into().unwrap());
    *p += 4;
    if len <= 0 {
        return Err(Error::Format("empty or UTF-16 string in the directory index"));
    }
    let len = len as usize - 1; // without the NUL
    if *p + len + 1 > bytes.len() {
        return Err(Error::Truncated("string past the end"));
    }
    let s = String::from_utf8_lossy(&bytes[*p..*p + len]).into_owned();
    *p += len + 1;
    Ok(s)
}

/// Reads the directory index, returning the mount point and the files in
/// walk order.
pub fn read_directory(bytes: &[u8]) -> Result<(String, Vec<(String, u32)>), Error> {
    let mut p = 0usize;
    let mount_point = string(bytes, &mut p)?;

    let count = |p: &mut usize, entry: usize, what: &'static str| -> Result<usize, Error> {
        if *p + 4 > bytes.len() {
            return Err(Error::Truncated(what));
        }
        let n = u32::from_le_bytes(bytes[*p..*p + 4].try_into().unwrap()) as usize;
        *p += 4;
        if n
            .checked_mul(entry)
            .map_or(true, |taken| *p + taken > bytes.len())
        {
            return Err(Error::Truncated(what));
        }
        Ok(n)
    };

    let dir_count = count(&mut p, 16, "directory entries")?;
    let mut dirs = Vec::with_capacity(dir_count);
    for i in 0..dir_count {
        let e = &bytes[p + i * 16..p + i * 16 + 16];
        dirs.push([
            u32::from_le_bytes(e[0..4].try_into().unwrap()),
            u32::from_le_bytes(e[4..8].try_into().unwrap()),
            u32::from_le_bytes(e[8..12].try_into().unwrap()),
            u32::from_le_bytes(e[12..16].try_into().unwrap()),
        ]);
    }
    p += dir_count * 16;

    let file_count = count(&mut p, 12, "file entries")?;
    let mut files = Vec::with_capacity(file_count);
    for i in 0..file_count {
        let e = &bytes[p + i * 12..p + i * 12 + 12];
        files.push([
            u32::from_le_bytes(e[0..4].try_into().unwrap()),
            u32::from_le_bytes(e[4..8].try_into().unwrap()),
            u32::from_le_bytes(e[8..12].try_into().unwrap()),
        ]);
    }
    p += file_count * 12;

    let string_count = count(&mut p, 1, "strings")?;
    let mut names = Vec::with_capacity(string_count);
    for _ in 0..string_count {
        names.push(string(bytes, &mut p)?);
    }

    // Walk from the root's first child, prefixing each file's name with the
    // directories above it. The root (entry 0) is its own case: its files
    // sit directly under the mount point.
    let mut out = Vec::new();
    let valid = |i: u32, len: usize| i != NONE && (i as usize) < len;
    let files_from = |first_file: u32, path: &str, out: &mut Vec<(String, u32)>| -> Result<(), Error> {
        let mut file_i = first_file;
        while valid(file_i, files.len()) {
            let [name_i, next, user_data] = files[file_i as usize];
            let Some(file_name) = names.get(name_i as usize) else {
                return Err(Error::Format("file name out of range"));
            };
            out.push((
                if path.is_empty() {
                    file_name.clone()
                } else {
                    format!("{path}/{file_name}")
                },
                user_data,
            ));
            file_i = next;
        }
        Ok(())
    };
    let mut stack: Vec<(u32, String)> = Vec::new();
    if let Some(root) = dirs.first() {
        let [_, first_child, _, first_file] = *root;
        if valid(first_child, dirs.len()) {
            stack.push((first_child, String::new()));
        }
        files_from(first_file, "", &mut out)?;
    }
    while let Some((dir_i, prefix)) = stack.pop() {
        if !valid(dir_i, dirs.len()) {
            return Err(Error::Format("directory index out of range"));
        }
        let [name_i, first_child, next_sibling, first_file] = dirs[dir_i as usize];
        let name = names.get(name_i as usize).cloned().unwrap_or_default();
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if valid(next_sibling, dirs.len()) {
            stack.push((next_sibling, prefix));
        }
        if valid(first_child, dirs.len()) {
            stack.push((first_child, path.clone()));
        }
        files_from(first_file, &path, &mut out)?;
    }
    Ok((mount_point, out))
}
