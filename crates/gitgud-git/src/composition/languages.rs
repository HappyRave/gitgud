/// The programming or markup language of a file named `name`, by GitHub's names. Data and prose
/// (JSON, YAML, Markdown…) have none, as on GitHub.
pub(super) fn language(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "cmakelists.txt" => return Some("CMake"),
        "makefile" | "gnumakefile" => return Some("Makefile"),
        "dockerfile" => return Some("Dockerfile"),
        "jenkinsfile" => return Some("Groovy"),
        _ => {}
    }
    let (stem, ext) = lower.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    Some(match ext {
        "cs" | "csx" => "C#",
        "shader" => "ShaderLab",
        "hlsl" | "hlsli" | "cginc" | "compute" | "fx" | "fxh" | "raytrace" => "HLSL",
        "glsl" | "vert" | "frag" | "geom" | "comp" | "tesc" | "tese" => "GLSL",
        "wgsl" => "WGSL",
        "metal" => "Metal",
        "rs" => "Rust",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "svelte" => "Svelte",
        "vue" => "Vue",
        "astro" => "Astro",
        "html" | "htm" | "xhtml" => "HTML",
        "css" => "CSS",
        "scss" => "SCSS",
        "sass" => "Sass",
        "less" => "Less",
        "c" => "C",
        "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "inl" | "ipp" | "tpp" => "C++",
        "m" => "Objective-C",
        "mm" => "Objective-C++",
        "swift" => "Swift",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "scala" => "Scala",
        "groovy" | "gradle" => "Groovy",
        "py" | "pyw" => "Python",
        "go" => "Go",
        "rb" => "Ruby",
        "php" => "PHP",
        "lua" => "Lua",
        "gd" => "GDScript",
        "dart" => "Dart",
        "fs" | "fsx" => "F#",
        "vb" => "Visual Basic .NET",
        "ps1" | "psm1" | "psd1" => "PowerShell",
        "sh" | "bash" | "zsh" => "Shell",
        "bat" | "cmd" => "Batchfile",
        "nsi" | "nsh" => "NSIS",
        "cmake" => "CMake",
        "mk" => "Makefile",
        "dockerfile" => "Dockerfile",
        "pl" | "pm" => "Perl",
        "r" => "R",
        "jl" => "Julia",
        "hs" => "Haskell",
        "ex" | "exs" => "Elixir",
        "erl" => "Erlang",
        "clj" | "cljs" => "Clojure",
        "ml" | "mli" => "OCaml",
        "zig" => "Zig",
        "nim" => "Nim",
        "sol" => "Solidity",
        "asm" | "s" => "Assembly",
        "tex" => "TeX",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_code_and_leaves_data_and_prose_out() {
        for (name, is) in [
            ("Boat.cs", Some("C#")),
            ("Water.SHADER", Some("ShaderLab")),
            ("page.test.ts", Some("TypeScript")),
            ("Makefile", Some("Makefile")),
            ("CMakeLists.txt", Some("CMake")),
            ("Main.unity", None),
            ("Boat.cs.meta", None),
            ("package.json", None),
            ("README.md", None),
            ("LICENSE", None),
            (".c", None),
        ] {
            assert_eq!(language(name), is, "{name}");
        }
    }
}
