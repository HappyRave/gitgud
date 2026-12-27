/// Folders holding other people's code, wherever they are.
const VENDORED: [&str; 14] = [
    "node_modules",
    "bower_components",
    "vendor",
    "vendors",
    "third-party",
    "third_party",
    "thirdparty",
    "3rdparty",
    "3rd-party",
    "3rd_party",
    "extern",
    "external",
    "deps",
    "dist",
];
/// Folders of docs, only at the root.
const ROOT_DOCS: [&str; 8] = [
    "doc", "docs", "man", "example", "examples", "demo", "demos", "samples",
];

/// Whether GitHub leaves a file out of the languages for where it is or how it is named: other
/// people's code, docs and generated files.
pub(super) fn left_out(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let (folders, name) = lower.rsplit_once('/').unwrap_or(("", &lower));
    let mut folders = folders.split('/');
    let root = folders.next().unwrap_or_default();
    ROOT_DOCS.contains(&root)
        || std::iter::once(root)
            .chain(folders)
            .any(|f| f == "documentation" || VENDORED.contains(&f))
        || generated(name)
}

fn generated(name: &str) -> bool {
    [
        ".min.js",
        ".min.css",
        ".g.cs",
        ".g.i.cs",
        ".designer.cs",
        ".generated.cs",
        ".pb.go",
        ".pb.cc",
        ".pb.h",
        "_pb2.py",
        ".g.dart",
    ]
    .iter()
    .any(|end| name.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_docs_other_people_s_code_and_generated_files() {
        for path in [
            "docs/lab/index.html",
            "a/Documentation/x.html",
            "web/node_modules/x/index.js",
            "Assets/ThirdParty/Feel/Feel.cs",
            "Assets/Input/Controls.g.cs",
            "site/app.min.js",
        ] {
            assert!(left_out(path), "{path}");
        }
        for path in [
            "main.rs",
            "Assets/Scripts/docs/Page.cs",
            "Assets/Distance.cs",
            "src/external.ts",
        ] {
            assert!(!left_out(path), "{path}");
        }
    }
}
