use anyhow::{bail, Result};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const PAYLOAD_MARKER: &[u8] = b"TAIX_PAYLOAD_END";

/// 定位 exe 末尾追加的负载区间，只读取文件尾元数据。
fn locate_payload(file: &mut fs::File, invalid_msg: &str) -> Result<(u64, usize)> {
    let file_size = file.seek(SeekFrom::End(0))?;
    let metadata_size = (PAYLOAD_MARKER.len() + 8) as u64;

    if file_size < metadata_size {
        bail!("{invalid_msg}");
    }

    let marker_offset = file_size - metadata_size;
    file.seek(SeekFrom::Start(marker_offset))?;

    let mut marker_buf = [0u8; 16];
    file.read_exact(&mut marker_buf)?;
    if marker_buf != PAYLOAD_MARKER {
        bail!("{invalid_msg}");
    }

    let mut size_buf = [0u8; 8];
    file.read_exact(&mut size_buf)?;
    let payload_size = u64::from_le_bytes(size_buf);

    if payload_size == 0 || payload_size > marker_offset {
        bail!("{invalid_msg}");
    }

    Ok((marker_offset - payload_size, payload_size as usize))
}

pub fn extract_to(dest: &Path, invalid_msg: &str) -> Result<()> {
    let payload = read_payload_from_exe(invalid_msg)?;
    if payload.is_empty() {
        bail!("{invalid_msg}");
    }

    fs::create_dir_all(dest)?;

    let temp_7z = dest.join(".temp_payload.7z");
    fs::write(&temp_7z, &payload)?;

    let result = sevenz_rust2::decompress_file(&temp_7z, dest);

    let _ = fs::remove_file(&temp_7z);

    result?;

    Ok(())
}

fn read_payload_from_exe(invalid_msg: &str) -> Result<Vec<u8>> {
    let exe_path = std::env::current_exe()?;
    let mut file = fs::File::open(&exe_path)?;

    let (payload_start, payload_size) = locate_payload(&mut file, invalid_msg)?;
    file.seek(SeekFrom::Start(payload_start))?;

    let mut payload = vec![0u8; payload_size];
    file.read_exact(&mut payload)?;

    Ok(payload)
}

pub fn has_payload() -> bool {
    let Ok(exe_path) = std::env::current_exe() else {
        return false;
    };
    let Ok(mut file) = fs::File::open(&exe_path) else {
        return false;
    };
    locate_payload(&mut file, "").is_ok()
}
