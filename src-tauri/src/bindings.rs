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

    format!(
        "// @generated by tauri-specta — run `UPDATE_BINDINGS=1 cargo test -p gitgud bindings_are_up_to_date` to update.\n\n/* Types */\n{types_block}\n\nexport interface BackendCommands {{\n{}\n}}\n",
        commands.join("\n")
    )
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
