mod languages;
mod rules;

use std::collections::HashMap;

use gix::ObjectId;
use gix::attrs::StateRef;
use gix::bstr::ByteSlice;
use gix::traverse::tree::Recorder;
use gix::worktree::stack::state::attributes::Source;
use rayon::prelude::*;
use serde::Serialize;

use crate::lfs::{MAX_POINTER_BYTES, parse_lfs_pointer};
use crate::repo::{Error, Repo, head_tree_or_empty, read_err};
use crate::sync::lock;

/// What a repo is made of at HEAD, by weight.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Composition {
    /// Programming and markup languages by GitHub's rule, biggest first: docs, other people's
    /// code, generated files and data are left out.
    pub code: Vec<Share>,
    /// Every file by what it is, biggest first, LFS files at their real size.
    pub kinds: Vec<Share>,
    pub lfs_files: usize,
    /// Files of a partial clone that aren't downloaded, so left out.
    pub missing: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename = "CompositionShare", rename_all = "camelCase")]
pub struct Share {
    pub name: String,
    pub bytes: u64,
    pub files: usize,
}

/// A blob's size, its LFS object's for a pointer.
#[derive(Clone, Copy)]
struct Weight {
    bytes: u64,
    lfs: bool,
}

/// The last answer with its tree, and the weight of its blobs: a new commit only reads its own.
#[derive(Clone, Default)]
struct CompositionCache {
    last: Option<(ObjectId, Composition)>,
    weights: HashMap<ObjectId, Weight>,
}

/// What `.gitattributes` says of a file, over the usual rules.
#[derive(Default)]
struct Marks {
    /// `linguist-vendored`, `-generated` or `-documentation`: out when any is set, in when one
    /// is unset and none is set.
    left_out: Option<bool>,
    detectable: Option<bool>,
    language: Option<String>,
}

const LINGUIST: [&str; 5] = [
    "linguist-vendored",
    "linguist-generated",
    "linguist-documentation",
    "linguist-detectable",
    "linguist-language",
];

impl Repo {
    /// Reads what the repo is made of at HEAD; empty before the first commit.
    ///
    /// # Errors
    /// [`Error::Read`] when HEAD's tree or a file in it can't be read.
    pub fn composition(&self) -> Result<Composition, Error> {
        let gix = self.gix();
        let tree = head_tree_or_empty(&gix)?;
        let slot = self.caches.get_carry::<CompositionCache>(false);
        let known = {
            let cache = lock(&slot);
            if let Some((id, answer)) = &cache.last
                && *id == tree.id
            {
                return Ok(answer.clone());
            }
            cache.weights.clone()
        };
        let mut recorder = Recorder::default();
        tree.traverse()
            .breadthfirst(&mut recorder)
            .map_err(read_err)?;
        let files: Vec<(String, ObjectId)> = recorder
            .records
            .into_iter()
            .filter(|e| e.mode.is_blob())
            .map(|e| (e.filepath.to_string(), e.oid))
            .collect();
        let weights: Vec<Option<Weight>> = files
            .par_iter()
            .map_init(
                || self.gix(),
                |gix, (path, id)| match known.get(id) {
                    Some(weight) => Ok(Some(*weight)),
                    None => weigh(gix, path, *id),
                },
            )
            .collect::<Result<_, Error>>()?;
        let marks = self.marks(&files)?;

        let unity = files
            .iter()
            .any(|(path, _)| path.ends_with("ProjectSettings/ProjectVersion.txt"));
        let mut answer = Composition::default();
        let (mut code, mut kinds) = (HashMap::new(), HashMap::new());
        for (at, ((path, _), weight)) in files.iter().zip(&weights).enumerate() {
            let Some(weight) = weight else {
                answer.missing += 1;
                continue;
            };
            answer.lfs_files += usize::from(weight.lfs);
            let name = path.rsplit('/').next().unwrap_or(path);
            let language = languages::language(name);
            add(&mut kinds, kind(name, language.is_some(), unity), *weight);
            if let Some(language) = counted(path, language, marks.get(&at)) {
                add(&mut code, &language, *weight);
            }
        }
        answer.code = biggest_first(code);
        answer.kinds = biggest_first(kinds);
        *lock(&slot) = CompositionCache {
            last: Some((tree.id, answer.clone())),
            weights: files
                .iter()
                .zip(weights)
                .filter_map(|((_, id), w)| Some((*id, w?)))
                .collect(),
        };
        Ok(answer)
    }

    /// The `linguist-*` attributes by place in `files`, only of files that have some.
    fn marks(&self, files: &[(String, ObjectId)]) -> Result<HashMap<usize, Marks>, Error> {
        let mut out = HashMap::new();
        let mut used = false;
        for (path, id) in files {
            if path == ".gitattributes" || path.ends_with("/.gitattributes") {
                used |= self.blob(*id)?.contains_str("linguist-");
            }
        }
        if !used {
            return Ok(out);
        }
        let gix = self.gix();
        let index = self.cached_index()?;
        let mut stack = gix
            .attributes_only(&index, Source::WorktreeThenIdMapping)
            .map_err(read_err)?;
        let mut found = stack.selected_attribute_matches(LINGUIST);
        for (at, (path, _)) in files.iter().enumerate() {
            stack
                .at_entry(path.as_str(), None)
                .map_err(read_err)?
                .matching_attributes(&mut found);
            let mut marks = Marks::default();
            let mut any = false;
            for found in found.iter_selected() {
                let name = found.assignment.name.as_str();
                let on = match found.assignment.state {
                    StateRef::Set => true,
                    StateRef::Unset => false,
                    StateRef::Value(v) if name == "linguist-language" => {
                        marks.language = Some(v.as_bstr().to_string());
                        any = true;
                        continue;
                    }
                    StateRef::Value(v) => v.as_bstr() != "false",
                    StateRef::Unspecified => continue,
                };
                any = true;
                if name == "linguist-detectable" {
                    marks.detectable = Some(on);
                } else {
                    marks.left_out = Some(on || marks.left_out == Some(true));
                }
            }
            if any {
                out.insert(at, marks);
            }
        }
        Ok(out)
    }
}

/// The language `path` counts for, if any.
fn counted(path: &str, language: Option<&str>, marks: Option<&Marks>) -> Option<String> {
    let language = marks
        .and_then(|m| m.language.as_deref())
        .or(language)?
        .to_owned();
    let out = marks
        .and_then(|m| m.left_out)
        .unwrap_or_else(|| rules::left_out(path));
    let detectable = marks.and_then(|m| m.detectable).unwrap_or(true);
    (!out && detectable).then_some(language)
}

/// `None` for a blob a partial clone didn't download.
fn weigh(gix: &gix::Repository, path: &str, id: ObjectId) -> Result<Option<Weight>, Error> {
    let Some(header) = gix.try_find_header(id).map_err(read_err)? else {
        return Ok(None);
    };
    let bytes = header.size();
    // `.meta` files are small too, and a Unity repo has one per asset.
    if bytes <= MAX_POINTER_BYTES && !path.ends_with(".meta") {
        let blob = gix.find_blob(id).map_err(read_err)?;
        if let Some((_, bytes)) = parse_lfs_pointer(&blob.data) {
            return Ok(Some(Weight { bytes, lfs: true }));
        }
    }
    Ok(Some(Weight { bytes, lfs: false }))
}

fn kind(name: &str, code: bool, unity: bool) -> &'static str {
    if code {
        return "Code";
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "tga" | "psd" | "psb" | "tif" | "tiff" | "exr" | "hdr" | "bmp"
        | "gif" | "webp" | "avif" | "svg" | "ico" | "icns" | "dds" | "ktx" | "ktx2" => {
            if unity {
                "Textures"
            } else {
                "Images"
            }
        }
        "fbx" | "obj" | "blend" | "glb" | "gltf" | "dae" | "stl" | "ply" | "max" | "ma" | "mb"
        | "3ds" | "usd" | "usda" | "usdc" | "usdz" | "abc" => "Models",
        "wav" | "mp3" | "ogg" | "flac" | "aif" | "aiff" | "wma" | "m4a" | "opus" | "bank"
        | "bnk" | "wem" => "Audio",
        "unity" | "prefab" => "Scenes and prefabs",
        _ => "Other",
    }
}

fn add(to: &mut HashMap<String, (u64, usize)>, name: &str, weight: Weight) {
    let (bytes, files) = to.entry(name.to_owned()).or_default();
    *bytes += weight.bytes;
    *files += 1;
}

fn biggest_first(shares: HashMap<String, (u64, usize)>) -> Vec<Share> {
    let mut shares: Vec<Share> = shares
        .into_iter()
        .map(|(name, (bytes, files))| Share { name, bytes, files })
        .collect();
    shares.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    shares
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestRepo;

    fn shares(shares: &[Share]) -> Vec<(&str, u64, usize)> {
        shares
            .iter()
            .map(|s| (s.name.as_str(), s.bytes, s.files))
            .collect()
    }

    fn read(test: &TestRepo) -> Composition {
        crate::repo::open(test.path())
            .unwrap()
            .composition()
            .unwrap()
    }

    #[test]
    fn weighs_languages_by_github_s_rule_and_every_file_by_kind() {
        let test = TestRepo::init();
        let pointer = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 5000\n",
            "a".repeat(64)
        );
        test.write("Assets/Boat.cs", "0123456789")
            .write("Assets/Water.shader", "01234")
            .write("Assets/ThirdParty/Feel.cs", "012")
            .write("Assets/Hull.png", &pointer)
            .write("Assets/Main.unity", "0123456")
            .write("ProjectSettings/ProjectVersion.txt", "0")
            .write("docs/page.html", "01")
            .commit_all("init");
        let c = read(&test);
        assert_eq!(shares(&c.code), [("C#", 10, 1), ("ShaderLab", 5, 1)]);
        assert_eq!(
            shares(&c.kinds),
            [
                ("Textures", 5000, 1),
                ("Code", 20, 4),
                ("Scenes and prefabs", 7, 1),
                ("Other", 1, 1)
            ]
        );
        assert_eq!((c.lfs_files, c.missing), (1, 0));
    }

    #[test]
    fn gitattributes_have_the_last_word() {
        let test = TestRepo::init();
        test.write(
            ".gitattributes",
            "gen.ts linguist-generated\nvendor/mine.ts -linguist-vendored\n\
             *.tpl linguist-language=HTML\nquiet.rs -linguist-detectable\n",
        )
        .write("gen.ts", "0123")
        .write("vendor/mine.ts", "012345")
        .write("vendor/theirs.ts", "01")
        .write("page.tpl", "012")
        .write("quiet.rs", "01234567")
        .commit_all("init");
        assert_eq!(
            shares(&read(&test).code),
            [("TypeScript", 6, 1), ("HTML", 3, 1)]
        );
    }

    #[test]
    fn follows_head_and_is_empty_before_the_first_commit() {
        let test = TestRepo::init();
        assert_eq!(read(&test), Composition::default());
        test.write("a.rs", "01").commit_all("one");
        let repo = crate::repo::open(test.path()).unwrap();
        assert_eq!(shares(&repo.composition().unwrap().code), [("Rust", 2, 1)]);
        test.write("a.rs", "01234").commit_all("two");
        assert_eq!(shares(&repo.composition().unwrap().code), [("Rust", 5, 1)]);
    }
}
