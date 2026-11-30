//! TODO markers: found in comments only, in every supported language,
//! updated incrementally, cached, and configurable.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use ferrule_indexer::{Index, TodoConfig, TodoItem, TodoMatcher, find_todos};
use ferrule_syntax::LanguageRegistry;

fn registry() -> Arc<LanguageRegistry> {
    let mut registry = LanguageRegistry::default();
    for def in ferrule_lang_js::languages()
        .into_iter()
        .chain(ferrule_lang_css::languages())
        .chain(ferrule_lang_html::languages())
        .chain(ferrule_lang_yaml::languages())
        .chain(ferrule_lang_markdown::languages())
    {
        registry.register(def).unwrap();
    }
    Arc::new(registry)
}

fn todos(path: &str, text: &str) -> Vec<TodoItem> {
    find_todos(&registry(), Path::new(path), text, &TodoMatcher::default())
}

fn lines(items: &[TodoItem]) -> Vec<(u32, &str)> {
    items.iter().map(|i| (i.line, i.tag.as_str())).collect()
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn all(index: &Index) -> Vec<(String, Vec<(u32, String)>)> {
    index
        .todos()
        .map(|(path, items)| {
            (
                path.to_owned(),
                items.iter().map(|i| (i.line, i.tag.clone())).collect(),
            )
        })
        .collect()
}

fn paths(index: &Index) -> Vec<String> {
    all(index).into_iter().map(|(p, _)| p).collect()
}

#[test]
fn a_marker_in_a_comment_is_found_and_the_same_text_in_a_string_is_not() {
    let text = "\
// TODO: line comment
const a = \"TODO: not a comment\";
const b = 'FIXME in a string';
const c = `TODO in ${\"a template\"}`;
const TODOS = 1; // not a marker word, this one is: FIXME
/* FIXME block
 * second line TODO */
const re = /TODO/;
";
    let found = todos("a.ts", text);
    assert_eq!(
        lines(&found),
        [(0, "TODO"), (4, "FIXME"), (5, "FIXME"), (6, "TODO")]
    );
    assert_eq!(found[0].text, "TODO: line comment");
    assert_eq!(found[2].text, "FIXME block");
    assert_eq!(
        found[3].text, "TODO",
        "the closing */ is not part of the text"
    );
    assert_eq!(found[1].column, 52);
}

#[test]
fn columns_count_utf16_units() {
    let found = todos("a.ts", "const s = \"😀\"; // 日本 TODO later\n");
    assert_eq!(found.len(), 1);
    // `const s = "😀"; // 日本 ` is 22 UTF-16 units (the emoji takes two).
    assert_eq!(found[0].column, 22);
    assert_eq!(found[0].text, "TODO later");
}

#[test]
fn every_language_with_comments_works() {
    let cases: [(&str, &str, &[u32]); 9] = [
        ("a.js", "// TODO js\nlet s = 'TODO';\n", &[0]),
        ("a.tsx", "const x = <div>{/* FIXME jsx */}</div>;\n", &[0]),
        ("a.css", "/* TODO css */\na { content: \"TODO\"; }\n", &[0]),
        ("a.scss", "// TODO scss\n/* FIXME scss block */\n", &[0, 1]),
        ("a.html", "<!-- TODO html -->\n<p>TODO text</p>\n", &[0]),
        (
            "a.vue",
            "<template><!-- TODO template --></template>\n<script>\n// FIXME in script\nconst s = 'TODO';\n</script>\n<style>\n/* TODO style */\n</style>\n",
            &[0, 2, 6],
        ),
        (
            "a.svelte",
            "<script>\n  // TODO svelte script\n</script>\n<!-- FIXME markup -->\n<p>TODO</p>\n",
            &[1, 3],
        ),
        ("a.yaml", "# TODO yaml\nkey: TODO value\n", &[0]),
        (
            "a.md",
            "TODO in markdown text\n\n```ts\n// TODO in a code fence\n```\n",
            &[],
        ),
    ];
    for (path, text, expected) in cases {
        let found = todos(path, text);
        let got: Vec<u32> = found.iter().map(|i| i.line).collect();
        assert_eq!(got, expected, "{path}: {found:?}");
    }
}

#[test]
fn a_file_of_an_unknown_type_or_without_a_marker_gives_nothing() {
    assert!(todos("a.unknown", "// TODO x\n").is_empty());
    assert!(todos("a.ts", "// nothing here\n").is_empty());
    assert!(todos("a.json", "{ \"a\": \"TODO\" }\n").is_empty());
}

#[test]
fn patterns_and_case_sensitivity_come_from_the_config() {
    let registry = registry();
    let text = "// todo lower\n// TODO upper\n// HACK: workaround\n// @review please\n";
    let find = |config: &TodoConfig| {
        let matcher = TodoMatcher::new(config);
        find_todos(&registry, Path::new("a.ts"), text, &matcher)
    };
    assert_eq!(lines(&find(&TodoConfig::default())), [(1, "TODO")]);
    let insensitive = TodoConfig {
        case_sensitive: false,
        ..TodoConfig::default()
    };
    assert_eq!(lines(&find(&insensitive)), [(0, "todo"), (1, "TODO")]);
    let custom = TodoConfig {
        patterns: vec![r"\bHACK\b".into(), r"@review".into()],
        case_sensitive: true,
    };
    let found = find(&custom);
    assert_eq!(lines(&found), [(2, "HACK"), (3, "@review")]);
    assert_eq!(found[0].pattern, 0);
    assert_eq!(found[1].pattern, 1);
    assert_eq!(found[1].text, "@review please");
}

#[test]
fn an_invalid_pattern_is_reported_and_the_others_still_work() {
    let matcher = TodoMatcher::new(&TodoConfig {
        patterns: vec!["(unclosed".into(), r"\bTODO\b".into(), String::new()],
        case_sensitive: true,
    });
    assert_eq!(matcher.invalid(), ["(unclosed".to_owned(), String::new()]);
    let found = find_todos(&registry(), Path::new("a.ts"), "// TODO ok\n", &matcher);
    assert_eq!(found.len(), 1);
    let none = TodoMatcher::new(&TodoConfig {
        patterns: vec!["(".into()],
        case_sensitive: true,
    });
    assert!(none.is_empty());
}

#[test]
fn the_index_skips_ignored_and_excluded_directories() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, ".gitignore", "dist\n*.gen.ts\n");
    write(root, "src/a.ts", "// TODO keep\n");
    write(root, "src/b.gen.ts", "// TODO generated\n");
    write(root, "dist/bundle.js", "// TODO built\n");
    write(root, "node_modules/lib/index.js", "// TODO vendored\n");
    write(root, ".git/hooks/x.js", "// TODO internal\n");
    let (index, _) = Index::build(root, &registry(), None, &|| false).unwrap();
    assert_eq!(
        all(&index),
        [("src/a.ts".to_owned(), vec![(0, "TODO".to_owned())])]
    );
}

#[test]
fn edits_creates_and_deletes_update_the_index_and_report_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let reg = registry();
    write(root, "src/a.ts", "// TODO one\n");
    write(root, "src/b.ts", "const x = 1;\n");
    write(root, "src/sub/c.ts", "// FIXME three\n");
    let (mut index, _) = Index::build(root, &reg, None, &|| false).unwrap();
    assert_eq!(index.todos().count(), 2);

    // An edit that adds a marker, one that removes it, and a new file.
    write(root, "src/b.ts", "const x = 1;\n// TODO added later\n");
    write(
        root,
        "src/a.ts",
        "// nothing now, longer so the size differs\n",
    );
    write(root, "src/new.ts", "/* FIXME fresh */\n");
    let report = index.update_files(
        &reg,
        &[
            root.join("src/a.ts"),
            root.join("src/b.ts"),
            root.join("src/new.ts"),
        ],
    );
    assert_eq!(report.todo_paths, ["src/a.ts", "src/b.ts", "src/new.ts"]);
    assert_eq!(paths(&index), ["src/b.ts", "src/new.ts", "src/sub/c.ts"]);

    // An edit elsewhere in the file that leaves the markers alone.
    write(
        root,
        "src/b.ts",
        "const x = 1; // a longer first line\n// TODO added later\n",
    );
    let report = index.update_files(&reg, &[root.join("src/b.ts")]);
    assert!(report.todo_paths.is_empty(), "{report:?}");

    // Deleting a file and a directory.
    fs::remove_file(root.join("src/new.ts")).unwrap();
    fs::remove_dir_all(root.join("src/sub")).unwrap();
    let report = index.update_files(&reg, &[root.join("src/new.ts"), root.join("src/sub")]);
    assert_eq!(report.todo_paths, ["src/new.ts", "src/sub/c.ts"]);
    assert_eq!(paths(&index), ["src/b.ts"]);
}

#[test]
fn a_new_directory_reports_the_markers_it_brings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let reg = registry();
    write(root, "a.ts", "const a = 1;\n");
    let (mut index, _) = Index::build(root, &reg, None, &|| false).unwrap();
    write(root, "pkg/deep/x.ts", "// TODO deep\n");
    let report = index.update_files(&reg, &[root.join("pkg")]);
    assert_eq!(report.todo_paths, ["pkg/deep/x.ts"]);
    assert_eq!(paths(&index), ["pkg/deep/x.ts"]);
}

#[test]
fn the_cache_keeps_markers_and_is_dropped_when_the_patterns_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let reg = registry();
    write(root, "a.ts", "// TODO one\n// HACK two\n");
    write(root, "b.ts", "const b = 1;\n");
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = cache_dir.path().join("index.json");
    let (index, _) = Index::build(root, &reg, None, &|| false).unwrap();
    index.save_cache(&cache).unwrap();

    let loaded = Index::load_cache(&cache, root).unwrap();
    let (again, stats) = Index::build_with(
        root,
        &reg,
        Arc::new(TodoMatcher::default()),
        Some(loaded),
        &|| false,
    )
    .unwrap();
    assert_eq!((stats.reused, stats.parsed), (2, 0));
    assert_eq!(all(&again), all(&index));

    let hack = Arc::new(TodoMatcher::new(&TodoConfig {
        patterns: vec![r"\bHACK\b".into()],
        case_sensitive: true,
    }));
    let loaded = Index::load_cache(&cache, root).unwrap();
    let (changed, stats) = Index::build_with(root, &reg, hack, Some(loaded), &|| false).unwrap();
    assert_eq!((stats.reused, stats.parsed), (0, 2));
    assert_eq!(
        all(&changed),
        [("a.ts".to_owned(), vec![(1, "HACK".to_owned())])]
    );
}

#[test]
fn switching_patterns_on_a_built_index_finds_the_new_markers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let reg = registry();
    write(root, "a.ts", "// TODO one\n// HACK two\n");
    let (mut index, _) = Index::build(root, &reg, None, &|| false).unwrap();
    let hack = Arc::new(TodoMatcher::new(&TodoConfig {
        patterns: vec![r"\bHACK\b".into()],
        case_sensitive: true,
    }));
    assert_eq!(
        index.set_todo_matcher(&reg, Arc::new(TodoMatcher::default()), &|| false),
        Some(0),
        "same patterns: nothing to do"
    );
    assert_eq!(index.set_todo_matcher(&reg, hack, &|| false), Some(1));
    assert_eq!(
        all(&index),
        [("a.ts".to_owned(), vec![(1, "HACK".to_owned())])]
    );
    assert_eq!(
        index.set_todo_matcher(&reg, Arc::new(TodoMatcher::default()), &|| true),
        None
    );
    assert_eq!(all(&index).len(), 1, "a cancelled switch changes nothing");
}

#[test]
fn a_warm_index_of_the_react_fixture_is_ready_in_under_200_ms() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/react-ts");
    let reg = registry();
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = cache_dir.path().join("index.json");
    let (cold, stats) = Index::build(&fixture, &reg, None, &|| false).unwrap();
    assert!(stats.files >= 10, "{stats:?}");
    cold.save_cache(&cache).unwrap();

    let started = Instant::now();
    let loaded = Index::load_cache(&cache, &fixture).unwrap();
    let (warm, stats) = Index::build_with(
        &fixture,
        &reg,
        Arc::new(TodoMatcher::default()),
        Some(loaded),
        &|| false,
    )
    .unwrap();
    let elapsed = started.elapsed();
    assert_eq!(stats.parsed, 0, "everything comes from the cache");
    assert_eq!(warm.todos().count(), cold.todos().count());
    assert!(elapsed.as_millis() < 200, "took {elapsed:?}");
}

#[test]
fn odd_and_unfinished_input_never_panics() {
    let reg = registry();
    let matcher = TodoMatcher::default();
    let long_line = format!("// TODO {}\n", "x".repeat(100_000));
    let inputs = [
        "",
        "/* TODO never closed",
        "// TODO at the very end without a newline",
        "<!-- TODO unterminated html",
        "const s = `TODO ${",
        "// TODO crlf\r\n// FIXME second\r\n",
        "\u{feff}// TODO after a byte order mark\n",
        "// 😀😀😀 TODO emoji before\n",
        long_line.as_str(),
    ];
    for path in [
        "a.ts", "a.css", "a.html", "a.vue", "a.svelte", "a.yaml", "a.md",
    ] {
        for text in inputs {
            let found = find_todos(&reg, Path::new(path), text, &matcher);
            let lines = text.matches('\n').count() as u32;
            for item in found {
                assert!(item.line <= lines, "{path}: {item:?}");
            }
        }
    }
    // Every prefix of a file with markers (as when the text changes under the reader).
    let text = "<script>\n// TODO a 日本\nconst s = 'TODO';\n</script>\n<!-- FIXME b -->\n";
    for (index, _) in text.char_indices() {
        let _ = find_todos(&reg, Path::new("a.vue"), &text[..index], &matcher);
    }
}

#[test]
fn a_file_that_changes_or_vanishes_while_the_index_updates_is_handled() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let reg = registry();
    write(root, "a.ts", "// TODO one\n");
    let (mut index, _) = Index::build(root, &reg, None, &|| false).unwrap();
    // Reported as changed, but gone by the time it is read.
    fs::remove_file(root.join("a.ts")).unwrap();
    let report = index.update_files(&reg, &[root.join("a.ts")]);
    assert_eq!(report.todo_paths, ["a.ts"]);
    assert_eq!(index.todos().count(), 0);
    // A directory reported that does not exist.
    let report = index.update_files(&reg, &[root.join("never/was")]);
    assert!(report.todo_paths.is_empty());
    // A file that is not valid UTF-8 text is skipped, not fatal.
    fs::write(
        root.join("bin.ts"),
        [0xff, 0xfe, b'/', b'/', b' ', b'T', b'O', b'D', b'O'],
    )
    .unwrap();
    index.update_files(&reg, &[root.join("bin.ts")]);
}
