use yaml_rust2::YamlLoader;
use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser};

/// Lists and maps inside each other, well past what Unity writes: the tree is read, copied and
/// dropped recursively, so a deeper one would overflow the stack.
const MAX_DEPTH: usize = 128;

/// Reads `text`; the loader holds its documents.
///
/// # Errors
/// Why it can't be read: it isn't YAML, it nests too deep, or it uses aliases, which Unity
/// never writes and which can make a small file expand without end.
pub(crate) fn load_yaml(text: &str) -> Result<YamlLoader, String> {
    // `YamlLoader::load_from_str` recurses at each level before any limit could apply.
    let mut parser = Parser::new_from_str(text);
    let mut loader = YamlLoader::default();
    let mut depth = 0;
    let mut ended = 0;
    loop {
        let (event, mark) = parser.next_token().map_err(|e| e.to_string())?;
        match event {
            Event::StreamEnd => break,
            Event::SequenceStart(..) | Event::MappingStart(..) => depth += 1,
            Event::SequenceEnd | Event::MappingEnd => depth -= 1,
            Event::DocumentEnd => ended += 1,
            Event::Alias(_) => return Err("it uses YAML aliases".into()),
            _ => {}
        }
        if depth > MAX_DEPTH {
            return Err(format!("it nests more than {MAX_DEPTH} levels"));
        }
        loader.on_event(event, mark);
    }
    // The loader keeps its one error, a repeated key, to itself: it stops adding documents.
    if loader.documents().len() < ended {
        return Err("a key is there twice".into());
    }
    Ok(loader)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_yaml_crate_reads() {
        for text in [
            "",
            "a: 1\nb:\n- x\n- {c: 2.5, d: ~}\n",
            "--- 1\n--- [a, 'b']\n",
            "\"quoted \\u00e9\"",
        ] {
            assert_eq!(
                load_yaml(text).unwrap().documents(),
                YamlLoader::load_from_str(text).unwrap(),
                "{text:?}"
            );
        }
        for text in ["a: 1\na: 2\n", "a: [1", "a: *nowhere"] {
            assert!(YamlLoader::load_from_str(text).is_err() && load_yaml(text).is_err());
        }
    }

    #[test]
    fn refuses_deep_nesting_and_aliases() {
        let nested = |levels: usize| format!("{}x", "- ".repeat(levels));
        assert!(load_yaml(&nested(MAX_DEPTH)).is_ok());
        assert!(load_yaml(&nested(MAX_DEPTH + 1)).is_err());
        assert!(load_yaml(&"[".repeat(100_000)).is_err());
        assert!(load_yaml("a: &x [1]\nb: [*x, *x]\n").is_err());
    }
}
