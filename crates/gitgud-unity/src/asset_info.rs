use std::io::Read;

use serde::Serialize;

use gitgud_git::repo::{Error, Repo, read_err};
use gitgud_git::version::Version;
use gitgud_media::preview::{file_bytes, local_file};

/// How much of a file [`UnityAssetInfo::read`] looks at to tell text from binary.
const HEAD: usize = 64 * 1024;

/// What a Unity YAML-extension file holds, for picking its viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UnityAssetInfo {
    /// Stored in Unity's binary format (Asset Serialization isn't Force Text).
    pub binary: bool,
    /// Unity class id of the first object (114 MonoBehaviour, 43 Mesh, 21 Material…).
    pub class_id: Option<u32>,
    pub size: u64,
    /// GameObjects in the file (a scene's or prefab's object count).
    pub objects: u32,
}

/// Whether a Unity file is stored as text, and the class of its first object.
///
/// # Errors
/// As [`file_bytes`].
pub fn unity_asset_info(
    repo: &Repo,
    path: &str,
    version: &Version,
) -> Result<UnityAssetInfo, Error> {
    // A binary asset (TerrainData, hundreds of MB) is told by its head alone; a huge text
    // scene/prefab streams in chunks so it never loads the whole file into memory.
    let info = if let Some(file) = local_file(repo, path, version)? {
        let size = std::fs::metadata(&file).map_err(read_err)?.len();
        UnityAssetInfo::read(std::fs::File::open(&file).map_err(read_err)?, size)
    } else {
        let bytes = file_bytes(repo, None, path, version, 0)?;
        UnityAssetInfo::read(bytes.as_slice(), bytes.len() as u64)
    };
    info.map_err(read_err)
}

impl UnityAssetInfo {
    fn read(mut file: impl Read, size: u64) -> std::io::Result<Self> {
        let mut head = Vec::with_capacity(HEAD);
        file.by_ref().take(HEAD as u64).read_to_end(&mut head)?;
        if head.contains(&0) {
            return Ok(Self {
                binary: true,
                class_id: None,
                size,
                objects: 0,
            });
        }
        let class_id = String::from_utf8_lossy(&head)
            .lines()
            .find_map(gitgud_git::unity_scan::parse_doc_header)
            .map(|(class, _, _)| class);
        let marker = b"\n--- !u!1 &";
        let overlap = marker.len() - 1;
        let finder = memchr::memmem::Finder::new(marker);
        let mut objects =
            u32::from(head.starts_with(&marker[1..])) + finder.find_iter(&head).count() as u32;
        let mut carry = head.len().min(overlap);
        let mut buf = vec![0u8; overlap + HEAD];
        buf[..carry].copy_from_slice(&head[head.len() - carry..]);
        loop {
            let n = match file.read(&mut buf[carry..]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            let total = carry + n;
            objects += finder.find_iter(&buf[..total]).count() as u32;
            carry = total.min(overlap);
            buf.copy_within(total - carry..total, 0);
        }
        Ok(Self {
            binary: false,
            class_id,
            size,
            objects,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitgud_git::testing::TestRepo;

    #[test]
    fn a_big_binary_asset_is_told_by_its_head_with_its_full_size() {
        let repo = TestRepo::init();
        let mut terrain = vec![0u8; 300_000];
        terrain[100] = 7;
        std::fs::write(repo.path().join("Island.asset"), &terrain).unwrap();
        repo.write(
            "Ship.prefab",
            "%YAML 1.1\n--- !u!1 &1\nGameObject:\n--- !u!1 &2\nGameObject:\n",
        )
        .commit_all("assets");
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        for version in [Version::Worktree, Version::Head] {
            let info = unity_asset_info(&r, "Island.asset", &version).unwrap();
            assert_eq!((info.binary, info.size), (true, 300_000), "{version:?}");
            let prefab = unity_asset_info(&r, "Ship.prefab", &version).unwrap();
            assert_eq!((prefab.binary, prefab.objects), (false, 2), "{version:?}");
        }
    }

    #[test]
    fn tells_text_from_binary_unity_files_and_reads_the_class() {
        let read = |text: &[u8]| UnityAssetInfo::read(text, text.len() as u64).unwrap();
        let so = read(
            b"%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!114 &11400000\nMonoBehaviour:\n",
        );
        assert_eq!((so.binary, so.class_id), (false, Some(114)));
        let bin = read(b"\0\0\0\0\x16\0\0\0unity binary");
        assert_eq!((bin.binary, bin.class_id), (true, None));
        let scene = read(
            b"--- !u!29 &1\nOcclusionCullingSettings:\n--- !u!1 &5\nGameObject:\n--- !u!4 &6\nTransform:\n--- !u!1 &7\nGameObject:\n--- !u!1001 &8\nPrefabInstance:\n",
        );
        assert_eq!(scene.objects, 2);
        assert_eq!(read(b"--- !u!1 &5\nGameObject:\n").objects, 1);
        let mut long = vec![b'\n'; HEAD - 5];
        long.extend(b"\n--- !u!1 &5\nGameObject:\n");
        assert_eq!(read(&long).objects, 1, "a header cut by the first read");
    }
}
