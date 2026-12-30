use std::path::Path;

use specta::Type;
use specta::datatype::{DataType, Fields, NamedReferenceType, Primitive, Reference};

struct FiniteFloats(specta_typescript::Typescript);

impl tauri_specta::LanguageExt for FiniteFloats {
    type Error = <specta_typescript::Typescript as tauri_specta::LanguageExt>::Error;

    fn export(
        self,
        cfg: &tauri_specta::BuilderConfiguration,
        path: &Path,
    ) -> Result<(), Self::Error> {
        let mut cfg = cfg.clone();
        let number = <specta_typescript::Number as Type>::definition(&mut specta::Types::default());

        cfg.types.for_each_named_mut(|ndt| {
            if ndt.generics.iter().any(|g| g.default.is_some()) {
                for g in ndt.generics.to_mut() {
                    if let Some(default) = &mut g.default {
                        cast_floats(default, &number);
                    }
                }
            }
            if let Some(dt) = &mut ndt.ty {
                cast_floats(dt, &number);
            }
        });
        for cmd in &mut cfg.commands {
            for arg in &mut cmd.args {
                cast_floats(&mut arg.ty, &number);
            }
            if let Some(result) = &mut cmd.result {
                cast_floats(result, &number);
            }
        }

        self.0.export(&cfg, path)
    }
}

fn cast_floats(dt: &mut DataType, number: &DataType) {
    match dt {
        DataType::Primitive(Primitive::f16 | Primitive::f32 | Primitive::f64) => {
            *dt = number.clone();
        }
        DataType::Primitive(_)
        | DataType::Generic(_)
        | DataType::Reference(Reference::Opaque(_)) => {}
        DataType::List(list) => cast_floats(&mut list.ty, number),
        DataType::Map(map) => {
            cast_floats(map.key_ty_mut(), number);
            cast_floats(map.value_ty_mut(), number);
        }
        DataType::Struct(s) => cast_floats_fields(&mut s.fields, number),
        DataType::Enum(e) => {
            for (_, variant) in &mut e.variants {
                cast_floats_fields(&mut variant.fields, number);
            }
        }
        DataType::Tuple(tuple) => {
            for dt in &mut tuple.elements {
                cast_floats(dt, number);
            }
        }
        DataType::Nullable(inner) => cast_floats(inner, number),
        DataType::Intersection(types) => {
            for dt in types {
                cast_floats(dt, number);
            }
        }
        DataType::Reference(Reference::Named(reference)) => match &mut reference.inner {
            NamedReferenceType::Recursive(_) => {}
            NamedReferenceType::Inline { dt, .. } => cast_floats(dt, number),
            NamedReferenceType::Reference { generics, .. } => {
                for (_, dt) in generics {
                    cast_floats(dt, number);
                }
            }
        },
    }
}

fn cast_floats_fields(fields: &mut Fields, number: &DataType) {
    match fields {
        Fields::Unit => {}
        Fields::Unnamed(fields) => {
            for field in &mut fields.fields {
                if let Some(dt) = &mut field.ty {
                    cast_floats(dt, number);
                }
            }
        }
        Fields::Named(fields) => {
            for (_, field) in &mut fields.fields {
                if let Some(dt) = &mut field.ty {
                    cast_floats(dt, number);
                }
            }
        }
    }
}

fn export_bindings_ts() -> String {
    let dir = tempfile::tempdir().expect("temp dir");
    let raw_path = dir.path().join("bindings.ts");
    crate::specta_builder::<tauri::Wry>()
        .mocks()
        .export(
            FiniteFloats(specta_typescript::Typescript::default()),
            &raw_path,
        )
        .expect("export tauri-specta bindings");
    let raw = std::fs::read_to_string(&raw_path)
        .expect("read exported bindings")
        .replace("\r\n", "\n");

    let types_start = raw
        .find("\n/* Types */\n")
        .expect("/* Types */ section in exported bindings")
        + "\n/* Types */\n".len();
    let types_end = raw[types_start..]
        .find("\n/* Tauri Specta runtime */\n")
        .expect("/* Tauri Specta runtime */ marker in exported bindings")
        + types_start;
    let types_block = raw[types_start..types_end].trim();

    let mock_start = raw
        .find("\nexport type MockCommandHandlers = {\n")
        .expect("MockCommandHandlers block in exported bindings")
        + "\nexport type MockCommandHandlers = {\n".len();
    let mock_end = raw[mock_start..]
        .find("\n};\n")
        .expect("closing brace for MockCommandHandlers")
        + mock_start;
    let mock_body = &raw[mock_start..mock_end];

    let mut commands = Vec::new();
    for line in mock_body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        commands.push(transform_mock_handler_line(trimmed));
    }
    assert!(
        !commands.is_empty(),
        "no commands found in MockCommandHandlers"
    );

    let (types_block, commands_block) =
        collapse_phased_types(types_block, &commands.join("\n"), EXTRA_PHASED_ROOTS);

    let lfs_bytes = gitgud_core::lfs::AUTO_FETCH_MAX_BYTES;
    let cache_bytes = gitgud_core::disk_cache::BUDGET;
    format!(
        "// @generated by tauri-specta — run `UPDATE_BINDINGS=1 cargo test -p gitgud bindings_are_up_to_date` to update.\n\n/** Larger LFS files are only fetched when asked for. */\nexport const LFS_AUTO_FETCH_MAX_BYTES = {lfs_bytes};\n/** What the preview cache of a repo may keep on disk. */\nexport const PREVIEW_CACHE_MAX_BYTES = {cache_bytes};\n\n/* Types */\n{types_block}\n\nexport interface BackendCommands {{\n{commands_block}\n}}\n"
    )
}

#[derive(Clone)]
struct TypeDecl {
    leading: String,
    name: String,
    header_rest: String,
    body: String,
}

/// The types no command's arguments or result name, in the direction they cross: those
/// `specta_builder` registers with `typ`, and the commands' error.
const EXTRA_PHASED_ROOTS: &[&str] = &[
    "JobError_Serialize",
    "News_Serialize",
    "FetchManyProgress_Serialize",
    "CommitOptions_Deserialize",
];

/// Panics on a root that isn't a type, or a split type that neither the commands nor the roots reach.
fn collapse_phased_types(types_block: &str, commands: &str, roots: &[&str]) -> (String, String) {
    use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

    let Some(decls) = parse_type_decls(types_block) else {
        return (types_block.to_owned(), commands.to_owned());
    };
    let by_name: HashMap<&str, &TypeDecl> = decls.iter().map(|d| (d.name.as_str(), d)).collect();

    // Find every `(Base, Base_Serialize, Base_Deserialize)` split triple.
    let mut split_bases: HashSet<String> = HashSet::new();
    for d in &decls {
        if !d.header_rest.is_empty() {
            continue;
        }
        let ser = format!("{}_Serialize", d.name);
        let de = format!("{}_Deserialize", d.name);
        if !by_name.contains_key(ser.as_str()) || !by_name.contains_key(de.as_str()) {
            continue;
        }
        let union_a = format!("{ser} | {de}");
        let union_b = format!("{de} | {ser}");
        let norm = d.body.trim();
        if norm == union_a || norm == union_b {
            split_bases.insert(d.name.clone());
        }
    }

    if split_bases.is_empty() {
        return (types_block.to_owned(), commands.to_owned());
    }

    // BFS transitive reachability from BackendCommands and explicit event/helper roots.
    let mut reachable: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    for tok in ident_tokens(commands) {
        if by_name.contains_key(tok) && reachable.insert(tok.to_owned()) {
            queue.push_back(tok.to_owned());
        }
    }
    for root in roots {
        assert!(
            by_name.contains_key(root),
            "EXTRA_PHASED_ROOTS names {root}, which isn't exported"
        );
        if reachable.insert((*root).to_owned()) {
            queue.push_back((*root).to_owned());
        }
    }
    while let Some(name) = queue.pop_front() {
        if let Some(decl) = by_name.get(name.as_str()) {
            for tok in ident_tokens(&decl.body) {
                if by_name.contains_key(tok) && reachable.insert(tok.to_owned()) {
                    queue.push_back(tok.to_owned());
                }
            }
        }
    }

    // Decide which split triples can collapse (fixed point handles nested bidirectional types).
    let mut rewrites: BTreeMap<String, String> = BTreeMap::new();
    let mut dropped: HashSet<String> = HashSet::new();
    let mut rename_to: HashMap<String, String> = HashMap::new();
    let mut pending: Vec<String> = split_bases.iter().cloned().collect();
    pending.sort();

    // First pass: unidirectional triples (and unreachable triples).
    let mut both_reachable = Vec::new();
    for base in pending {
        let ser = format!("{base}_Serialize");
        let de = format!("{base}_Deserialize");
        match (reachable.contains(&ser), reachable.contains(&de)) {
            (false, false) => {
                panic!("{base} is exported but never used: add {ser} or {de} to EXTRA_PHASED_ROOTS")
            }
            (true, false) => {
                dropped.insert(base.clone());
                dropped.insert(de);
                rename_to.insert(ser.clone(), base.clone());
                rewrites.insert(ser, base);
            }
            (false, true) => {
                dropped.insert(base.clone());
                dropped.insert(ser);
                rename_to.insert(de.clone(), base.clone());
                rewrites.insert(de, base);
            }
            (true, true) => both_reachable.push(base),
        }
    }

    // Fixed-point pass: bidirectional triples that differ only by `?:` optionality.
    loop {
        let mut progressed = false;
        let mut remaining = Vec::new();
        for base in both_reachable {
            let ser = format!("{base}_Serialize");
            let de = format!("{base}_Deserialize");
            let ser_norm =
                normalize_optionality(&rewrite_idents(&by_name[ser.as_str()].body, &rewrites));
            let de_norm =
                normalize_optionality(&rewrite_idents(&by_name[de.as_str()].body, &rewrites));
            if ser_norm == de_norm {
                dropped.insert(base.clone());
                dropped.insert(de.clone());
                rename_to.insert(ser.clone(), base.clone());
                rewrites.insert(ser, base.clone());
                rewrites.insert(de, base);
                progressed = true;
            } else {
                remaining.push(base);
            }
        }
        both_reachable = remaining;
        if !progressed || both_reachable.is_empty() {
            break;
        }
    }

    let mut out_types = Vec::with_capacity(decls.len());
    for d in &decls {
        if dropped.contains(&d.name) {
            continue;
        }
        let name = rename_to.get(&d.name).unwrap_or(&d.name);
        let body = rewrite_idents(&d.body, &rewrites);
        out_types.push(format!(
            "{}export type {name}{} = {body};",
            d.leading, d.header_rest
        ));
    }

    (out_types.join("\n\n"), rewrite_idents(commands, &rewrites))
}

fn parse_type_decls(block: &str) -> Option<Vec<TypeDecl>> {
    let mut decls = Vec::new();
    let bytes = block.as_bytes();
    let mut pos = 0;

    while pos < bytes.len() {
        let start = pos;
        let export_off = block[pos..].find("export type ")?;
        // Ensure match is at the start of a line.
        let abs_export = pos + export_off;
        if abs_export > start && bytes[abs_export - 1] != b'\n' {
            pos = abs_export + 1;
            continue;
        }
        let leading = block[start..abs_export].trim_start_matches('\n').to_owned();
        let after_kw = abs_export + "export type ".len();
        let eq_off = block[after_kw..].find(" = ")?;
        let name_and_generics = &block[after_kw..after_kw + eq_off];
        let (name, header_rest) = match name_and_generics.find('<') {
            Some(i) => (&name_and_generics[..i], &name_and_generics[i..]),
            None => (name_and_generics, ""),
        };
        let body_start = after_kw + eq_off + " = ".len();
        let semi_abs = find_top_level_semi(block, body_start)?;
        let body = block[body_start..semi_abs].to_owned();
        pos = semi_abs + 1;
        while pos < bytes.len() && bytes[pos] == b'\n' {
            pos += 1;
        }
        decls.push(TypeDecl {
            leading,
            name: name.to_owned(),
            header_rest: header_rest.to_owned(),
            body,
        });
    }
    Some(decls)
}

fn find_top_level_semi(s: &str, from: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut in_block_comment = false;
    let mut in_line_comment = false;
    let mut chars = s[from..].char_indices().peekable();

    while let Some((rel, ch)) = chars.next() {
        if in_line_comment {
            if ch == '\n' {
                in_line_comment = false;
            }
            continue;
        }
        if in_block_comment {
            if ch == '*' && chars.peek().is_some_and(|&(_, next)| next == '/') {
                chars.next();
                in_block_comment = false;
            }
            continue;
        }
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '/' if chars.peek().is_some_and(|&(_, next)| next == '/') => {
                chars.next();
                in_line_comment = true;
            }
            '/' if chars.peek().is_some_and(|&(_, next)| next == '*') => {
                chars.next();
                in_block_comment = true;
            }
            '"' | '\'' => quote = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => return Some(from + rel),
            _ => {}
        }
    }
    None
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_quoted(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn ident_tokens(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            i = skip_quoted(bytes, i);
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if is_ident_char(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_char(bytes[i]) {
                i += 1;
            }
            tokens.push(&s[start..i]);
        } else {
            i += 1;
        }
    }
    tokens
}

fn rewrite_idents(s: &str, rewrites: &std::collections::BTreeMap<String, String>) -> String {
    if rewrites.is_empty() {
        return s.to_owned();
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let end = skip_quoted(bytes, i);
            out.push_str(&s[i..end]);
            i = end;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            let start = i;
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push_str(&s[start..i]);
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            out.push_str(&s[start..i]);
            continue;
        }
        if is_ident_char(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_char(bytes[i]) {
                i += 1;
            }
            let tok = &s[start..i];
            if let Some(repl) = rewrites.get(tok) {
                out.push_str(repl);
            } else {
                out.push_str(tok);
            }
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn normalize_optionality(body: &str) -> String {
    body.replace("?: ", ": ")
}

fn transform_mock_handler_line(line: &str) -> String {
    let line = line.strip_suffix(',').unwrap_or(line);
    let (name, sig) = line
        .split_once(": ")
        .unwrap_or_else(|| panic!("malformed mock handler line: {line}"));
    let (params, ret) = sig
        .split_once(" => ")
        .unwrap_or_else(|| panic!("malformed mock handler signature: {line}"));

    let (ok_type, promise_part) = ret
        .split_once(" | Promise<")
        .unwrap_or_else(|| panic!("expected `R | Promise<R>` in: {line}"));
    let promise_inner = promise_part
        .strip_suffix('>')
        .unwrap_or_else(|| panic!("unclosed Promise<> in: {line}"));
    assert_eq!(ok_type, promise_inner, "mismatched return union in: {line}");
    let result_ts = if ok_type == "void" { "null" } else { ok_type };

    let args_ts = if params == "()" {
        "Record<string, never>".to_owned()
    } else {
        let inner = params
            .strip_prefix("(args: { ")
            .and_then(|s| s.strip_suffix(" })"))
            .unwrap_or_else(|| panic!("unexpected args shape in: {line}"));
        let fields = split_top_level(inner, ';')
            .into_iter()
            .map(|field| {
                let (k, ty) = field
                    .split_once(": ")
                    .unwrap_or_else(|| panic!("malformed arg field `{field}` in: {line}"));
                let opt = if ty.ends_with(" | null") { "?" } else { "" };
                format!("{k}{opt}: {ty}")
            })
            .collect::<Vec<_>>()
            .join("; ");
        format!("{{ {fields} }}")
    };

    format!("  {name}: {{ args: {args_ts}; result: {result_ts} }};")
}

fn split_top_level(s: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut start = 0usize;

    for (idx, ch) in s.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '>' => {
                // Ignore `=>` arrows inside function/object types.
                let is_arrow = idx > 0 && s.as_bytes()[idx - 1] == b'=';
                if !is_arrow {
                    depth = depth.saturating_sub(1);
                }
            }
            c if c == sep && depth == 0 => {
                let piece = s[start..idx].trim();
                if !piece.is_empty() {
                    parts.push(piece);
                }
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

#[test]
fn bindings_are_up_to_date() {
    let generated = export_bindings_ts();
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/api/bindings.ts");

    if std::env::var_os("UPDATE_BINDINGS").is_some() {
        std::fs::write(&target, &generated).expect("write generated bindings.ts");
        return;
    }

    let current = std::fs::read_to_string(&target)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", target.display()))
        .replace("\r\n", "\n");
    assert!(
        current == generated,
        "{} is out of date; run `UPDATE_BINDINGS=1 cargo test -p gitgud bindings_are_up_to_date`",
        target.display()
    );
}

const NEWS: &str = "export type News = News_Serialize | News_Deserialize;

export type News_Deserialize = { a?: string };

export type News_Serialize = { a: string };";

#[test]
#[should_panic(expected = "News is exported but never used")]
fn a_registered_type_missing_from_the_roots_fails() {
    collapse_phased_types(NEWS, "", &[]);
}

#[test]
#[should_panic(expected = "names Gone_Serialize")]
fn a_root_that_is_no_longer_exported_fails() {
    collapse_phased_types(NEWS, "", &["News_Serialize", "Gone_Serialize"]);
}

#[test]
fn collapse_phased_types_handles_uni_optional_and_asymmetric_pairs() {
    let types = r#"export type Out = Out_Serialize | Out_Deserialize;

export type Out_Deserialize = { a?: string | null };

export type Out_Serialize = { a: string | null };

export type In = In_Serialize | In_Deserialize;

export type In_Deserialize = { b?: number | null };

export type In_Serialize = { b: number | null };

export type BiOpt = BiOpt_Serialize | BiOpt_Deserialize;

export type BiOpt_Deserialize = { c?: boolean | null; nested?: Out_Deserialize | null };

export type BiOpt_Serialize = { c: boolean | null; nested: Out_Serialize | null };

export type Asym = Asym_Serialize | Asym_Deserialize;

export type Asym_Deserialize = string | string[];

export type Asym_Serialize = string;"#;

    let cmds = "  f: { args: { x: In_Deserialize; y: BiOpt_Deserialize; z: Asym_Deserialize }; result: { o: Out_Serialize; b: BiOpt_Serialize; a: Asym_Serialize } };";
    let (out_types, out_cmds) = collapse_phased_types(types, cmds, &[]);

    assert!(
        out_types.contains("export type Out = { a: string | null };"),
        "{out_types}"
    );
    assert!(
        !out_types.contains("Out_Serialize") && !out_types.contains("Out_Deserialize"),
        "{out_types}"
    );

    assert!(
        out_types.contains("export type In = { b?: number | null };"),
        "{out_types}"
    );
    assert!(
        !out_types.contains("In_Serialize") && !out_types.contains("In_Deserialize"),
        "{out_types}"
    );

    assert!(
        out_types.contains("export type BiOpt = { c: boolean | null; nested: Out | null };"),
        "{out_types}"
    );
    assert!(
        !out_types.contains("BiOpt_Serialize") && !out_types.contains("BiOpt_Deserialize"),
        "{out_types}"
    );

    assert!(
        out_types.contains("Asym_Serialize") && out_types.contains("Asym_Deserialize"),
        "{out_types}"
    );
    assert!(
        out_cmds.contains("x: In; y: BiOpt; z: Asym_Deserialize")
            && out_cmds.contains("o: Out; b: BiOpt; a: Asym_Serialize"),
        "{out_cmds}"
    );
}
