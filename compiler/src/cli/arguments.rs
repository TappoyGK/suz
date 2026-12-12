//! CLIのコマンドとオプションを解析し、パスや文字列プール上限などの入力を検証する。
//!
//! 利用元: [`crate::cli`]。
//! 主な対象規則: `[tool.arguments]`、`[tool.symbol-pool-size]`。

use super::{Failure, Result};
use std::{ffi::OsString, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Build,
    Run,
    Check,
    EmitC,
}

impl Command {
    pub fn name(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Run => "run",
            Self::Check => "check",
            Self::EmitC => "emit-c",
        }
    }
}

pub enum Action {
    Help(Option<Command>),
    Version,
    Licenses,
    Execute(Options),
}

pub struct Options {
    pub color: suz::diagnostics::ColorChoice,
    pub foreign: super::foreign::ForeignOptions,
    pub command: Command,
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub environment: Option<PathBuf>,
    pub cc: Option<PathBuf>,
    pub optimization: OsString,
    pub force: bool,
    pub log_allow: bool,
    pub log_ignore: bool,
    pub log_arena: bool,
    pub arena_report: suz::ArenaReportOptions,
    pub log_level: suz::LogLevel,
    pub mode: suz::ArithmeticMode,
    pub symbol_pool_limit: suz::SymbolPoolLimit,
    pub arena: suz::ArenaOptions,
    pub parallel: suz::ParallelOptions,
}

fn invalid(message: impl std::fmt::Display) -> Failure {
    Failure::tool(2, "tool.arguments", message)
}

pub fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Action> {
    let Some(first) = args.next() else {
        let mut error = invalid("missing command");
        error.message.push('\n');
        error.message.push_str(super::help::USAGE);
        return Err(error);
    };
    let command = match first.to_str() {
        Some("--help" | "--version" | "--licenses") => {
            if args.next().is_some() {
                return Err(invalid("information options must be used alone"));
            }
            return Ok(match first.to_str() {
                Some("--help") => Action::Help(None),
                Some("--version") => Action::Version,
                _ => Action::Licenses,
            });
        }
        Some("build") => Command::Build,
        Some("run") => Command::Run,
        Some("check") => Command::Check,
        Some("emit-c") => Command::EmitC,
        _ => return Err(invalid(format!("unknown command: {}", first.display()))),
    };
    let mut foreign = super::foreign::ForeignOptions::default();
    let mut color = None;
    let mut input = None;
    let mut output = None;
    let mut optimization = None;
    let mut cc = None;
    let mut environment = None;
    let mut mode = None;
    let mut symbol_pool_limit = None;
    let mut parallel_degree: Option<Option<std::num::NonZeroU16>> = None;
    let mut parallel_prestart = false;
    let mut arena_sizes = [None; 3];
    let mut force = false;
    let mut log_allow = false;
    let mut log_ignore = false;
    let mut log_arena = false;
    let mut arena_format = None;
    let mut arena_report_capacity = None;
    let mut log_level = None;
    let mut help = false;
    let mut paths_only = false;
    while let Some(arg) = args.next() {
        let native = matches!(command, Command::Build | Command::Run);
        if !paths_only {
            match arg.to_str() {
                Some("--color") => {
                    if color.is_some() {
                        return Err(invalid("duplicate --color option"));
                    }
                    color = Some(match args.next().as_deref().and_then(|v| v.to_str()) {
                        Some("auto") => suz::diagnostics::ColorChoice::Auto,
                        Some("always") => suz::diagnostics::ColorChoice::Always,
                        Some("never") => suz::diagnostics::ColorChoice::Never,
                        _ => return Err(invalid("expected auto, always, or never after --color")),
                    });
                    continue;
                }
                Some(
                    option @ ("--include-dir" | "--library-dir" | "--link-library"
                    | "--link-object"),
                ) => {
                    let value = args.next().ok_or_else(|| {
                        Failure::tool(
                            2,
                            "tool.ffi-options",
                            format!("expected a value after {option}"),
                        )
                    })?;
                    foreign.push(option, value)?;
                    continue;
                }
                Some("--") => {
                    paths_only = true;
                    continue;
                }
                Some("--log-arena") if command != Command::Check => {
                    if log_arena {
                        return Err(Failure::tool(
                            2,
                            "tool.log-arena",
                            "duplicate --log-arena option",
                        ));
                    }
                    log_arena = true;
                    continue;
                }
                Some("--log-arena-format") if command != Command::Check => {
                    if arena_format.is_some() {
                        return Err(Failure::tool(
                            2,
                            "tool.arena-report-format",
                            "duplicate --log-arena-format option",
                        ));
                    }
                    let value = args.next().ok_or_else(|| {
                        Failure::tool(
                            2,
                            "tool.arena-report-format",
                            "expected FORMAT after --log-arena-format",
                        )
                    })?;
                    arena_format = Some(match value.to_str() {
                        Some("summary") => suz::ArenaReportFormat::Summary,
                        Some("tree") => suz::ArenaReportFormat::Tree,
                        Some("tree-bytes") => suz::ArenaReportFormat::TreeBytes,
                        Some("csv") => suz::ArenaReportFormat::Csv,
                        _ => {
                            return Err(Failure::tool(
                                2,
                                "tool.arena-report-format",
                                "expected summary, tree, tree-bytes, or csv",
                            ));
                        }
                    });
                    continue;
                }
                Some("--log-arena-limit") if command != Command::Check => {
                    if arena_report_capacity.is_some() {
                        return Err(Failure::tool(
                            2,
                            "tool.arena-report-limit",
                            "duplicate --log-arena-limit option",
                        ));
                    }
                    let value = args.next().ok_or_else(|| {
                        Failure::tool(
                            2,
                            "tool.arena-report-limit",
                            "expected COUNT after --log-arena-limit",
                        )
                    })?;
                    arena_report_capacity = Some(
                        value
                            .to_str()
                            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                            .and_then(|s| s.parse::<std::num::NonZeroU16>().ok())
                            .ok_or_else(|| {
                                Failure::tool(
                                    2,
                                    "tool.arena-report-limit",
                                    "expected 1..65535 after --log-arena-limit",
                                )
                            })?,
                    );
                    continue;
                }
                Some("--log-ignore") => {
                    if log_ignore {
                        return Err(Failure::tool(
                            2,
                            "tool.log-ignore",
                            "duplicate --log-ignore option",
                        ));
                    }
                    log_ignore = true;
                    continue;
                }
                Some("--log-level") => {
                    let invalid_level = |message| Failure::tool(2, "tool.log-level", message);
                    if log_level.is_some() {
                        return Err(invalid_level("duplicate --log-level option"));
                    }
                    let value = args
                        .next()
                        .ok_or_else(|| invalid_level("expected LEVEL after --log-level"))?;
                    log_level = Some(match value.to_str() {
                        Some("debug") => suz::LogLevel::Debug,
                        Some("info") => suz::LogLevel::Info,
                        Some("warn") => suz::LogLevel::Warn,
                        Some("error") => suz::LogLevel::Error,
                        Some("off") => suz::LogLevel::Off,
                        _ => {
                            return Err(invalid_level(
                                "expected debug, info, warn, error, or off after --log-level",
                            ));
                        }
                    });
                    continue;
                }
                Some("--log-allow") if !log_allow => {
                    log_allow = true;
                    continue;
                }
                Some("--help") if !help => {
                    help = true;
                    continue;
                }
                Some("-o") if matches!(command, Command::Build | Command::EmitC) => {
                    path_option(&mut output, &mut args, "-o")?;
                    continue;
                }
                Some("--cc") if native => {
                    path_option(&mut cc, &mut args, "--cc")?;
                    continue;
                }
                Some("--env") if command != Command::Check => {
                    path_option(&mut environment, &mut args, "--env")?;
                    continue;
                }
                Some("-O0" | "-O2") if native => {
                    if optimization.replace(arg).is_some() {
                        return Err(invalid("optimization options are mutually exclusive"));
                    }
                    continue;
                }
                Some(name @ ("--arena-initial" | "--arena-grow" | "--arena-limit"))
                    if command != Command::Check =>
                {
                    let error = |message: String| Failure::tool(2, "tool.arena-capacity", message);
                    let index = match name {
                        "--arena-initial" => 0,
                        "--arena-grow" => 1,
                        _ => 2,
                    };
                    if arena_sizes[index].is_some() {
                        return Err(error(format!("duplicate {name} option")));
                    }
                    let value = args
                        .next()
                        .ok_or_else(|| error(format!("expected SIZE after {name}")))?;
                    let bytes = match value.to_str() {
                        Some("unlimited") if index == 2 => 0,
                        Some("0") if index != 2 => 0,
                        Some(value) => parse_byte_count(value)
                            .map(|n| n.get())
                            .ok_or_else(|| error(format!("invalid byte count for {name}")))?,
                        None => return Err(error(format!("invalid byte count for {name}"))),
                    };
                    arena_sizes[index] = Some(bytes);
                    continue;
                }
                Some("--parallel") if command != Command::Check => {
                    let error = |message| Failure::tool(2, "tool.parallel", message);
                    if parallel_degree.is_some() {
                        return Err(error("duplicate --parallel option"));
                    }
                    let value = args
                        .next()
                        .ok_or_else(|| error("expected COUNT after --parallel"))?;
                    parallel_degree = Some(match value.to_str() {
                        Some("auto") => None,
                        Some(text)
                            if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) =>
                        {
                            Some(
                                text.parse::<std::num::NonZeroU16>()
                                    .ok()
                                    .filter(|n| n.get() <= 1024)
                                    .ok_or_else(|| {
                                        error("expected 1..1024 or auto after --parallel")
                                    })?,
                            )
                        }
                        _ => return Err(error("expected 1..1024 or auto after --parallel")),
                    });
                    continue;
                }
                Some("--parallel-prestart") if command != Command::Check => {
                    if parallel_prestart {
                        return Err(Failure::tool(
                            2,
                            "tool.parallel",
                            "duplicate --parallel-prestart option",
                        ));
                    }
                    parallel_prestart = true;
                    continue;
                }
                Some("--symbol-pool-limit") if command != Command::Check => {
                    if symbol_pool_limit.is_some() {
                        return Err(pool_size_error("duplicate --symbol-pool-limit option"));
                    }
                    let value = args.next().ok_or_else(|| {
                        pool_size_error("expected SIZE after --symbol-pool-limit")
                    })?;
                    symbol_pool_limit = Some(parse_pool_limit(&value)?);
                    continue;
                }
                Some("--force") if command == Command::Build && !force => {
                    force = true;
                    continue;
                }
                Some("--warn-unhandled-arithmetic" | "--deny-unhandled-arithmetic") => {
                    let value = if arg == "--warn-unhandled-arithmetic" {
                        suz::ArithmeticMode::Warn
                    } else {
                        suz::ArithmeticMode::Deny
                    };
                    if mode.replace(value).is_some() {
                        return Err(invalid(
                            "arithmetic diagnostic options are mutually exclusive",
                        ));
                    }
                    continue;
                }
                _ => {}
            }
            if arg.as_encoded_bytes().starts_with(b"-") {
                return Err(invalid(format!(
                    "invalid or duplicate option: {}",
                    arg.display()
                )));
            }
        }
        if arg.is_empty() || input.replace(PathBuf::from(arg)).is_some() {
            return Err(invalid("expected exactly one input file"));
        }
    }
    if help {
        return Ok(Action::Help(Some(command)));
    }
    if (arena_format.is_some() || arena_report_capacity.is_some()) && !log_arena {
        return Err(Failure::tool(
            2,
            "tool.log-arena",
            "--log-arena-format and --log-arena-limit require --log-arena",
        ));
    }
    let input = input.ok_or_else(|| invalid("missing input file"))?;
    if matches!(command, Command::Build | Command::EmitC) && output.is_none() {
        return Err(invalid("missing output path; use -o PATH"));
    }
    Ok(Action::Execute(Options {
        color: color.unwrap_or_default(),
        foreign,
        command,
        input,
        output,
        environment,
        cc,
        optimization: optimization.unwrap_or_else(|| "-O0".into()),
        force,
        log_allow,
        log_ignore,
        log_arena,
        arena_report: suz::ArenaReportOptions {
            format: arena_format.unwrap_or_default(),
            capacity: arena_report_capacity.unwrap_or(suz::ArenaReportOptions::default().capacity),
        },
        log_level: log_level.unwrap_or_default(),
        mode: mode.unwrap_or_default(),
        symbol_pool_limit: symbol_pool_limit.unwrap_or_default(),
        arena: suz::ArenaOptions {
            initial: arena_sizes[0].unwrap_or(suz::ArenaOptions::default().initial),
            grow: arena_sizes[1].unwrap_or(suz::ArenaOptions::default().grow),
            limit: arena_sizes[2].and_then(std::num::NonZeroU64::new),
        },
        parallel: suz::ParallelOptions {
            degree: parallel_degree.flatten(),
            prestart: parallel_prestart,
        },
    }))
}

fn path_option(
    slot: &mut Option<PathBuf>,
    args: &mut impl Iterator<Item = OsString>,
    name: &str,
) -> Result<()> {
    if slot.is_some() {
        return Err(invalid(format!("duplicate {name} option")));
    }
    let value = args
        .next()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid(format!("expected a path after {name}")))?;
    *slot = Some(value.into());
    Ok(())
}

fn pool_size_error(message: impl std::fmt::Display) -> Failure {
    Failure::tool(2, "tool.symbol-pool-size", message)
}

fn parse_pool_limit(value: &std::ffi::OsStr) -> Result<suz::SymbolPoolLimit> {
    let error = || {
        pool_size_error(
            "expected a positive byte count, K/M/G suffix, or unlimited for --symbol-pool-limit",
        )
    };
    let value = value.to_str().ok_or_else(error)?;
    if value == "unlimited" {
        return Ok(suz::SymbolPoolLimit::Unlimited);
    }
    parse_byte_count(value)
        .map(suz::SymbolPoolLimit::Bytes)
        .ok_or_else(error)
}

/// 両方の容量指定で共通の、正のバイト数と二進接頭辞だけを解析する。
fn parse_byte_count(value: &str) -> Option<std::num::NonZeroU64> {
    let (digits, multiplier) = match value.as_bytes().last() {
        Some(b'K') => (&value[..value.len() - 1], 1_024_u64),
        Some(b'M') => (&value[..value.len() - 1], 1_048_576_u64),
        Some(b'G') => (&value[..value.len() - 1], 1_073_741_824_u64),
        _ => (value, 1),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits
        .parse::<u64>()
        .ok()
        .and_then(|number| number.checked_mul(multiplier))
        .and_then(std::num::NonZeroU64::new)
}
