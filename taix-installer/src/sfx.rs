use anyhow::{bail, Result};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const PAYLOAD_MARKER: &[u8] = b"TAIX_PAYLOAD_END";
/// 记录随包插件目录清单；更新时用于清掉新包已移除的旧内置插件
const BUNDLED_PLUGINS_MARKER: &str = ".taix-installer-plugins";
/// 尚未写入清单的旧安装器版本只随包发布过 reminder；首次升级时按它兜底清理
const LEGACY_BUNDLED_PLUGINS: &[&str] = &["reminder"];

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

    let result = extract_payload(&temp_7z, dest);

    let _ = fs::remove_file(&temp_7z);

    result?;

    Ok(())
}

fn safe_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains(':')
        && !id.chars().any(|c| c.is_control())
}

/// 从 7z 条目名中提取顶层 `plugins/<id>/...` 的插件 id
fn plugin_id_from_entry(name: &str) -> Option<&str> {
    let normalized = name
        .trim_start_matches("./")
        .trim_start_matches(".\\");
    let mut parts = normalized.split(['/', '\\']);
    if parts.next()? != "plugins" {
        return None;
    }
    let id = parts.next()?;
    safe_plugin_id(id).then_some(id)
}

fn marker_path(dest: &Path) -> PathBuf {
    dest.join(BUNDLED_PLUGINS_MARKER)
}

fn read_bundled_plugins(dest: &Path) -> Vec<String> {
    match fs::read_to_string(marker_path(dest)) {
        Ok(text) => text
            .lines()
            .map(str::trim)
            .filter(|id| safe_plugin_id(id))
            .map(str::to_string)
            .collect(),
        // 没有清单 = 更早的安装器版本，按历史随包插件清理，避免首次升级漏删
        Err(_) => LEGACY_BUNDLED_PLUGINS.iter().map(|id| (*id).to_string()).collect(),
    }
}

fn write_bundled_plugins(dest: &Path, ids: &BTreeSet<String>) -> Result<()> {
    let content = ids.iter().cloned().collect::<Vec<_>>().join("\n");
    fs::write(marker_path(dest), content)?;
    Ok(())
}

fn remove_plugin_dir(dest: &Path, id: &str) -> Result<()> {
    let dir = dest.join("plugins").join(id);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// 解包并替换随包插件目录：同一 plugin id 的旧目录会先整体删除再解压，
/// 避免旧版本多出来的文件残留；安装目录里用户自装的其他插件目录保持不动。
fn extract_payload(archive: &Path, dest: &Path) -> Result<()> {
    // 旧版本记录过的内置插件如果在新包中已不存在，也一并清掉
    for id in read_bundled_plugins(dest) {
        remove_plugin_dir(dest, &id)?;
    }

    let mut cleaned: BTreeSet<String> = BTreeSet::new();
    let mut new_bundled: BTreeSet<String> = BTreeSet::new();
    let dest_root = dest.to_path_buf();

    let result = sevenz_rust2::decompress_file_with_extract_fn(
        archive,
        dest,
        |entry, reader, dest_path| {
            if let Some(id) = plugin_id_from_entry(entry.name()) {
                let id = id.to_string();
                new_bundled.insert(id.clone());
                if cleaned.insert(id.clone()) {
                    let dir = dest_root.join("plugins").join(&id);
                    if dir.exists() {
                        fs::remove_dir_all(&dir).map_err(sevenz_rust2::Error::from)?;
                    }
                }
            }
            sevenz_rust2::default_entry_extract_fn(entry, reader, dest_path)
        },
    );

    result?;
    write_bundled_plugins(dest, &new_bundled)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_id_parsing_accepts_only_safe_top_level_dirs() {
        assert_eq!(
            plugin_id_from_entry("plugins\\reminder\\plugin.json"),
            Some("reminder")
        );
        assert_eq!(
            plugin_id_from_entry("./plugins/reminder/ui/config.js"),
            Some("reminder")
        );
        assert_eq!(plugin_id_from_entry("plugins/"), None);
        assert_eq!(plugin_id_from_entry("plugins/../evil/plugin.json"), None);
        assert_eq!(plugin_id_from_entry("webui/index.html"), None);
    }

    #[test]
    fn bundled_plugin_marker_roundtrips() {
        let dir = std::env::temp_dir().join(format!(
            "taix-sfx-marker-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let mut ids = BTreeSet::new();
        ids.insert("reminder".to_string());
        ids.insert("demo".to_string());
        write_bundled_plugins(&dir, &ids).unwrap();
        let mut loaded = read_bundled_plugins(&dir);
        loaded.sort();
        assert_eq!(loaded, vec!["demo".to_string(), "reminder".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_marker_falls_back_to_legacy_bundled_plugins() {
        let dir = std::env::temp_dir().join(format!(
            "taix-sfx-legacy-marker-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_bundled_plugins(&dir), vec!["reminder".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }
}
