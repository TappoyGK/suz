use suz::diagnostics::{
    Applicability, ColorChoice, Edit, Help, Label, Presentation, Renderer, SourceFile, SourceId,
    Span,
};
use suz::{Diagnostic, ErrorKind};

#[test]
fn cli_renders_errors_warnings_and_color_without_changing_the_header() {
    use std::{fs, process::Command};
    let directory = crate::test_util::TemporaryDirectory::new();
    let input = directory.0.join("bad.suz");
    fs::write(
        &input,
        "fn main() -> u8 {\n    fix value: u8 = true\n    return 0\n}",
    )
    .unwrap();
    for command in ["check", "emit-c", "build", "run"] {
        for (color, no_color, colored) in [
            ("auto", "", false),
            ("auto", "1", false),
            ("always", "1", true),
            ("never", "", false),
        ] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_suz"));
            cmd.arg(command)
                .arg(&input)
                .args(["--color", color])
                .env("NO_COLOR", no_color);
            if matches!(command, "emit-c" | "build") {
                cmd.arg("-o").arg(directory.0.join("out"));
            }
            let output = cmd.output().unwrap();
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert_eq!(text.contains('\x1b'), colored);
            let plain = text.replace("\x1b[31m", "").replace("\x1b[0m", "");
            assert!(
                plain.starts_with(&format!("{}:2:21:", input.display())),
                "{plain}"
            );
            assert!(
                plain.contains("2 |     fix value: u8 = true\n  |                     ^^^^"),
                "{plain}"
            );
        }
    }
    for args in [
        vec!["--color"],
        vec!["--color", "bad"],
        vec!["--color=never"],
        vec!["--color", "never", "--color", "always"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_suz"))
            .arg("check")
            .arg(&input)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("[tool.arguments]")
        );
    }
    fs::write(
        &input,
        "fn main() -> u8 {\n    fix q: i8 = -1\n    return 0\n}",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_suz"))
        .arg("check")
        .arg(&input)
        .args(["--color", "never", "--warn-unhandled-arithmetic"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(
        text.contains(": warn: ") && text.contains("2 |     fix q: i8 = -1"),
        "{text}"
    );
}

#[test]
fn display_information_does_not_change_diagnostic_priority() {
    let source = b"fn main() -> u8 {\n    fix value: u8 = true\n    missing\n    return 0\n}";
    let checked = suz::check_source(source, suz::ArithmeticMode::Default).unwrap_err();
    let compiled = suz::compile(source).unwrap_err();
    assert_eq!(
        (checked.rule(), checked.line, checked.column),
        (compiled.rule(), compiled.line, compiled.column)
    );
    assert_eq!(checked.presentation, compiled.presentation);
    // 表示スパンは主位置に束縛せず、広い引用範囲を付けても主位置はそのまま。
    let mut broader = checked.clone();
    broader
        .presentation
        .as_mut()
        .unwrap()
        .primary
        .as_mut()
        .unwrap()
        .span
        .range = 0..source.len();
    assert_eq!(
        (broader.line, broader.column),
        (checked.line, checked.column)
    );
    let files = [SourceFile::new("wide.suz", source)];
    let renderer = Renderer {
        sources: &files,
        color: false,
    };
    assert_eq!(
        renderer.diagnostic(&broader).lines().next(),
        renderer.diagnostic(&checked).lines().next()
    );
    assert!(
        renderer
            .diagnostic(&broader)
            .contains("1 | fn main() -> u8 {")
    );
}

#[test]
fn short_lines_and_windows_at_the_right_edge_use_the_available_width() {
    for prefix in [
        "a".repeat(48),
        format!("\t{}", "日".repeat(24)),
        "e\u{301}".repeat(100),
    ] {
        let text = format!("{prefix}X");
        let files = [SourceFile::new("short", text.as_bytes())];
        let output = Renderer {
            sources: &files,
            color: false,
        }
        .diagnostic(&diagnostic(
            1,
            text.chars().count(),
            0,
            prefix.len()..text.len(),
        ));
        assert!(
            output.contains(&format!("1 | {}", text.replace('\t', "    "))),
            "{output}"
        );
        assert!(!output.contains("..."), "{output}");
    }
    let text = format!("{}X", "a".repeat(200));
    let files = [SourceFile::new("long", text.as_bytes())];
    let output = Renderer {
        sources: &files,
        color: false,
    }
    .diagnostic(&diagnostic(1, 201, 0, 200..201));
    assert!(
        output.contains(&format!("1 | ... {}X\n", "a".repeat(119))),
        "{output}"
    );
}

#[test]
fn headers_preserve_filenames_and_allowed_reasons() {
    use std::{fs, process::Command};
    let directory = crate::test_util::TemporaryDirectory::new();
    for name in ["a\tb.suz", "❤️.suz", "a\u{200b}.suz"] {
        let path = directory.0.join(name);
        fs::write(
            &path,
            "fn main() -> u8 {\n return 1 + 2 allow [diagnostic.arithmetic: ok ❤️]\n}",
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_suz"))
            .args([
                "check",
                "--color",
                "never",
                "--warn-unhandled-arithmetic",
                "--log-allow",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success());
        let text = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            text.lines().next().unwrap(),
            format!(
                "{}:2:11: allowed: integer arithmetic has no 'or' handler [diagnostic.arithmetic] ok ❤️",
                path.display()
            )
        );
        let files = [SourceFile::new(name, b"x")];
        let mut error = diagnostic(1, 1, 0, 0..1);
        error.related.push(diagnostic(1, 1, 0, 0..1));
        assert!(
            Renderer {
                sources: &files,
                color: false
            }
            .diagnostic(&error)
            .contains(&format!("  note: {name}:1:1:"))
        );
    }
}

#[test]
fn forced_color_does_not_rewrite_clang_or_program_output() {
    use std::{fs, process::Command};
    let directory = crate::test_util::TemporaryDirectory::new();
    let input = directory.0.join("input.suz");
    let environment = directory.0.join("env.c");
    fs::write(&input, "fn main() -> u8 { log info \"trigger\"\nreturn 7 }").unwrap();
    fs::write(&environment, "#error external_diagnostic\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_suz"))
        .args(["build", "--color", "always", "--env"])
        .arg(&environment)
        .arg(&input)
        .arg("-o")
        .arg(directory.0.join("program"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4));
    assert!(output.stdout.is_empty());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("error: external_diagnostic"), "{text}");
    assert!(
        !text.contains('\x1b') && !text.contains("input.suz:"),
        "{text}"
    );
    fs::write(
        &environment,
        r#"#include "suz_env.h"
#include <stdio.h>
#include <stdlib.h>
void *suz_env_alloc(size_t size) { return malloc(size); }
void suz_env_free(void *ptr) { free(ptr); }
void suz_env_log(suz_log_level level, const char *s, size_t n) {
    (void)level; (void)s; (void)n;
    static int written;
    if (written) return;
    written = 1;
    fputs("stdout\t❤️\n", stdout);
    fputs("stderr\033[32mraw\033[0m\n", stderr);
}
_Noreturn void suz_env_panic(void) { exit(101); }
"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_suz"))
        .args(["run", "--color", "always", "--env"])
        .arg(&environment)
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7), "{output:?}");
    assert_eq!(output.stdout, "stdout\t❤️\n".as_bytes());
    assert_eq!(output.stderr, b"stderr\x1b[32mraw\x1b[0m\n");
}

fn diagnostic(
    line: usize,
    column: usize,
    file: usize,
    range: std::ops::Range<usize>,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        ErrorKind::InvalidSource,
        line,
        column,
        "type.expected",
        "bad type",
    );
    diagnostic.presentation = Some(Box::new(Presentation {
        file: Some(SourceId(file)),
        primary: Some(Label {
            span: Span {
                file: SourceId(file),
                range,
            },
            text: "here".into(),
        }),
        helps: vec![],
    }));
    diagnostic
}

#[test]
fn unicode_tabs_and_crlf_use_display_cells_without_changing_columns() {
    let text = "\t日e\u{301}x\r\n";
    let files = [SourceFile::new("main.suz", text.as_bytes())];
    let x = text.find('x').unwrap();
    let error = diagnostic(1, 5, 0, x..x + 1);
    assert_eq!(
        Renderer {
            sources: &files,
            color: false
        }
        .diagnostic(&error),
        "main.suz:1:5: bad type [type.expected]\n  |\n1 |     日e\u{301}x\n  |        ^ here\n"
    );
}

#[test]
fn eof_and_half_open_multiline_ranges_keep_their_boundaries() {
    for (text, line, column, expected) in [
        (
            "",
            1,
            1,
            "empty:1:1: bad type [type.expected]\n  |\n1 | \n  | ^ here\n",
        ),
        (
            "a",
            1,
            2,
            "empty:1:2: bad type [type.expected]\n  |\n1 | a\n  |  ^ here\n",
        ),
        (
            "a\n",
            2,
            1,
            "empty:2:1: bad type [type.expected]\n  |\n2 | \n  | ^ here\n",
        ),
    ] {
        let files = [SourceFile::new("empty", text.as_bytes())];
        assert_eq!(
            Renderer {
                sources: &files,
                color: false
            }
            .diagnostic(&diagnostic(line, column, 0, text.len()..text.len())),
            expected
        );
    }
    let files = [SourceFile::new("a", b"abc\ndef\nghi\n")];
    let render = Renderer {
        sources: &files,
        color: false,
    };
    let output = render.diagnostic(&diagnostic(1, 2, 0, 0..4));
    assert!(output.contains("1 | abc"));
    assert!(!output.contains("2 |"));
    let output = render.diagnostic(&diagnostic(1, 2, 0, 0..10));
    assert!(output.contains("  | ...\n3 | ghi"));
    let output = render.diagnostic(&diagnostic(1, 2, 0, 0..7));
    assert!(output.contains("2 | def"));
    assert!(!output.contains("..."));
}

#[test]
fn notes_and_alternative_multi_edit_helps_preserve_the_provided_structure() {
    let files = [
        SourceFile::new("main.suz", b"abcd"),
        SourceFile::new("decl.suz", b"first\nsecond"),
    ];
    let mut error = diagnostic(1, 3, 0, 0..4);
    error.related.push(diagnostic(2, 1, 1, 6..12));
    error.related.push(diagnostic(1, 1, 1, 0..5));
    error.presentation.as_mut().unwrap().helps = vec![
        Help {
            message: "change both names".into(),
            applicability: Applicability::Certain,
            edits: vec![
                Edit {
                    span: Span {
                        file: SourceId(0),
                        range: 0..1,
                    },
                    replacement: "x".into(),
                },
                Edit {
                    span: Span {
                        file: SourceId(1),
                        range: 6..12,
                    },
                    replacement: "other".into(),
                },
            ],
        },
        Help {
            message: "using a different type".into(),
            applicability: Applicability::Maybe,
            edits: vec![],
        },
    ];
    let output = Renderer {
        sources: &files,
        color: false,
    }
    .diagnostic(&error);
    assert!(output.starts_with("main.suz:1:3:"));
    assert!(output.contains("  note: decl.suz:2:1:"));
    assert!(output.find("decl.suz:2:1: bad").unwrap() < output.find("decl.suz:1:1: bad").unwrap());
    assert!(output.contains("help: change both names\n    main.suz:1:1-1:2: replace with \"x\"\n    decl.suz:2:1-2:7: replace with \"other\""));
    assert!(output.contains("help: consider using a different type"));
}

#[test]
fn invalid_bytes_controls_long_lines_and_missing_sources_are_safe() {
    let files = [SourceFile::new("bad", b"a\xff\x1bb")];
    let output = Renderer {
        sources: &files,
        color: false,
    }
    .diagnostic(&diagnostic(1, 4, 0, 3..4));
    assert!(output.contains("1 | a\\xff\\u{1b}b\n  |            ^"));
    assert!(!output.contains('\x1b'));
    let text = format!("{}X{}", "a".repeat(10000), "b".repeat(10000));
    let files = [SourceFile::new("long", text.as_bytes())];
    let output = Renderer {
        sources: &files,
        color: false,
    }
    .diagnostic(&diagnostic(1, 10001, 0, 10000..10001));
    assert!(output.contains('X') && output.contains("...") && output.len() < 400);
    let combining = "\u{301}".repeat(10000);
    let files = [SourceFile::new("long", combining.as_bytes())];
    let output = Renderer {
        sources: &files,
        color: false,
    }
    .diagnostic(&diagnostic(1, 10001, 0, 20000..20000));
    assert!(output.len() < 2000);
    let mut error = diagnostic(0, 0, 0, 0..1);
    error.presentation = Some(Box::default());
    assert_eq!(
        Renderer {
            sources: &[],
            color: false
        }
        .diagnostic(&error),
        "suz: bad type [type.expected]\n"
    );
    assert!(
        !Renderer {
            sources: &[],
            color: false
        }
        .diagnostic(&diagnostic(1, 1, 2, 0..1))
        .contains(" |")
    );
}

#[test]
fn color_precedence_never_changes_non_color_content() {
    for tty in [false, true] {
        for no_color in [false, true] {
            assert_eq!(ColorChoice::Auto.enabled(tty, no_color), tty && !no_color);
            assert!(ColorChoice::Always.enabled(tty, no_color));
            assert!(!ColorChoice::Never.enabled(tty, no_color));
        }
    }
    let files = [SourceFile::new("a", b"x")];
    let error = diagnostic(1, 1, 0, 0..1);
    let colored = Renderer {
        sources: &files,
        color: true,
    }
    .diagnostic(&error);
    assert!(colored.contains("\x1b[31m"));
    let plain = colored.replace("\x1b[31m", "").replace("\x1b[0m", "");
    assert_eq!(
        plain,
        Renderer {
            sources: &files,
            color: false
        }
        .diagnostic(&error)
    );
}

#[test]
fn real_diagnostics_keep_exact_tokens_related_declarations_and_raw_crlf_offsets() {
    let source = "fn main() -> u8 {\r\n    fix value: u8 = true\r\n    return 0\r\n}\r\n";
    let error = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(
        (error.rule(), error.line, error.column),
        ("type.expected", 2, 21)
    );
    let span = &error
        .presentation
        .as_ref()
        .unwrap()
        .primary
        .as_ref()
        .unwrap()
        .span;
    assert_eq!(&source[span.range.clone()], "true");
    let source = "fn main() -> u8 {\nfix first=1\nfix first=2\nreturn 0\n}";
    let error = suz::compile(source.as_bytes()).unwrap_err();
    let primary = &error
        .presentation
        .as_ref()
        .unwrap()
        .primary
        .as_ref()
        .unwrap()
        .span;
    let related = &error.related[0]
        .presentation
        .as_ref()
        .unwrap()
        .primary
        .as_ref()
        .unwrap()
        .span;
    assert_eq!(&source[primary.range.clone()], "first");
    assert_eq!(&source[related.range.clone()], "first");
    assert!(related.range.start < primary.range.start);
    let source = b"fn main() -> u8 { //\xff";
    let error = suz::compile(source).unwrap_err();
    let span = &error
        .presentation
        .as_ref()
        .unwrap()
        .primary
        .as_ref()
        .unwrap()
        .span;
    assert_eq!(&source[span.range.clone()], b"\xff");
}
