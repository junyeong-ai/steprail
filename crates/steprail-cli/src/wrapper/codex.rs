//! `steprail-codex`: the wrapper a custom runtime profile of the `codex` protocol family names.
//! Outside a run, and for any call that is not `app-server`, it is Codex unchanged. In a run it
//! prepares the run and starts `codex app-server` in Codex's sandbox with the step tools as its MCP
//! server. When the run has a checkout, it stays between the daemon and Codex and relays the
//! daemon's requests, so Codex opens its threads at the checkout's root rather than in the workdir
//! the daemon names.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;

use serde_json::Value as Json;
use steprail_multica::{Multica, RunContext, RunIssue};
use toml::Value as Toml;

use super::{AGENT_CLI_SETTINGS, AgentCliSetting, Prepared, Refusal, STEP_TOOLS_TIMEOUT};
use crate::hidden;

/// The agent CLI, found on the daemon's `PATH`. The wrapper's own name differs, so it never finds
/// itself.
const PROGRAM: &str = "codex";

/// The subcommand the daemon runs a turn through. Any other call, such as `--version`, does no
/// agent work.
const APP_SERVER: &str = "app-server";

/// The step tools' name among Codex's MCP servers.
const STEP_TOOLS_SERVER: &str = "steprail";

/// The permission profile the wrapper defines and makes Codex's default.
const PROFILE: &str = "steprail";

/// The file the wrapper puts in the workdir and names as Codex's only project root marker, so
/// Codex reads the `AGENTS.md` files from the workdir, where the daemon writes its instructions,
/// down to the checkout's root.
const ROOT_MARKER: &str = "steprail-codex-root";

/// The oldest Codex whose permission profiles, MCP server environment and reviewer Steprail
/// verified (the sections on Codex's sandbox, reruns outside it and MCP servers in
/// `docs/premises.md`). An older one may ignore a key it does not know and run with less hidden
/// than the wrapper set, or ask the daemon, which grants every request, to rerun a command outside
/// the sandbox.
const OLDEST: [u64; 3] = [0, 174, 0];

/// The `-c` keys passed on as they came: the model and how it reasons, none of which reaches past
/// the sandbox.
const PASSED_KEYS: &[&str] = &[
    "model",
    "model_reasoning_effort",
    "model_reasoning_summary",
    "model_verbosity",
    "service_tier",
    "features.fast_mode",
];

/// The features `--enable` and `--disable` may name.
const PASSED_FEATURES: &[&str] = &["fast_mode"];

/// Runs `steprail-codex` with the arguments the daemon gave it.
pub(crate) fn main(args: Vec<OsString>) -> ExitCode {
    let run = match RunContext::from_env() {
        Ok(Some(run)) if args.iter().any(|arg| arg == APP_SERVER) => run,
        Ok(_) => {
            let mut codex = Command::new(PROGRAM);
            codex.args(args);
            return super::exec(codex);
        }
        Err(error) => return super::fail(&error),
    };
    let multica = Multica::from_env();
    let issue = match multica.run_issue(&run) {
        Ok(issue) => issue,
        Err(error) => return super::fail(&error),
    };
    match launch(&multica, issue.as_ref(), args) {
        Ok(Launch::Exec(codex)) => super::exec(codex),
        Ok(Launch::Relay { codex, from, to }) => relay(codex, &from, &to),
        Err(refusal) => super::refuse(&multica, issue.as_ref(), &refusal),
    }
}

/// How the wrapper becomes Codex.
enum Launch {
    /// The run has no checkout, so its threads open in the workdir as the daemon asks.
    Exec(Command),
    /// Threads the daemon opens in `from`, the workdir, open in `to`, the checkout's root.
    Relay {
        codex: Command,
        from: PathBuf,
        to: PathBuf,
    },
}

/// Checks what the daemon passed and the Codex it finds before the slow work, prepares the run,
/// and builds the command.
fn launch(
    multica: &Multica,
    issue: Option<&RunIssue>,
    args: Vec<OsString>,
) -> Result<Launch, Refusal> {
    let passed = passed(args)?;
    check_version(&version()?)?;
    check_servers(std::env::var_os("CODEX_HOME").map(PathBuf::from).as_deref())?;
    let step_tools = super::step_tools()?;
    let workdir = std::env::current_dir().map_err(Refusal::Workdir)?;
    let prepared = super::prepare(multica, issue.map(|issue| &issue.issue), workdir)?;
    let variables: Vec<String> = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .collect();
    let mut codex = Command::new(PROGRAM);
    codex
        .args(&passed)
        .args(overrides(&prepared, &step_tools, &variables)?)
        .current_dir(prepared.start());
    if prepared.checkout.is_none() {
        return Ok(Launch::Exec(codex));
    }
    fs::write(
        prepared.workdir.join(ROOT_MARKER),
        "Steprail names this file as Codex's project root marker, so Codex reads the AGENTS.md files from here down to the checkout's root.\n",
    )
    .map_err(Refusal::Workdir)?;
    Ok(Launch::Relay {
        codex,
        from: prepared.workdir.clone(),
        to: prepared.start().to_owned(),
    })
}

/// The arguments passed on: `app-server` and its stdio transport, and the `-c` keys and features
/// that concern only the model. Any other argument is refused, since what it does outside the
/// sandbox cannot be told.
fn passed(args: Vec<OsString>) -> Result<Vec<String>, Refusal> {
    let mut args = args
        .into_iter()
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| Refusal::Argument(arg.to_string_lossy().into_owned()))
        })
        .collect::<Result<Vec<String>, Refusal>>()?
        .into_iter();
    let mut passed = Vec::new();
    while let Some(arg) = args.next() {
        let (flag, attached) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_owned(), Some(value.to_owned()))
            }
            _ => (arg.clone(), None),
        };
        if flag == APP_SERVER {
            passed.push(arg);
            continue;
        }
        let allowed: fn(&str) -> bool = match flag.as_str() {
            "--listen" => |value| value == "stdio://",
            "-c" | "--config" => |value| {
                value
                    .split_once('=')
                    .is_some_and(|(key, _)| PASSED_KEYS.contains(&key.trim()))
            },
            "--enable" | "--disable" => |value| PASSED_FEATURES.contains(&value),
            _ => return Err(Refusal::Argument(arg)),
        };
        let value = match attached {
            Some(value) => value,
            None => args.next().ok_or_else(|| Refusal::Argument(flag.clone()))?,
        };
        if !allowed(&value) {
            return Err(Refusal::Argument(format!("{flag} {value}")));
        }
        passed.extend([flag, value]);
    }
    Ok(passed)
}

/// What `codex --version` prints.
fn version() -> Result<String, Refusal> {
    let output = Command::new(PROGRAM)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| Refusal::CodexVersion(format!("`{PROGRAM} --version`: {error}")))?;
    if !output.status.success() {
        return Err(Refusal::CodexVersion(format!(
            "`{PROGRAM} --version` failed ({})",
            output.status
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Refuses a Codex older than [`OLDEST`], or one whose version cannot be read.
fn check_version(printed: &str) -> Result<(), Refusal> {
    let found = printed
        .split_whitespace()
        .find_map(|word| {
            let parts: Vec<u64> = word
                .trim_start_matches('v')
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            <[u64; 3]>::try_from(parts).ok()
        })
        .ok_or_else(|| Refusal::CodexVersion(format!("no version in {:?}", printed.trim())))?;
    if found < OLDEST {
        return Err(Refusal::CodexVersion(format!(
            "{}.{}.{}",
            found[0], found[1], found[2]
        )));
    }
    Ok(())
}

/// Refuses when Codex's own configuration already has an MCP server named for the step tools: its
/// keys would mix with theirs.
fn check_servers(codex_home: Option<&Path>) -> Result<(), Refusal> {
    let Some(file) = codex_home.map(|home| home.join("config.toml")) else {
        return Ok(());
    };
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(Refusal::CodexConfig(format!("{}: {error}", file.display()))),
    };
    let config: toml::Table = text
        .parse()
        .map_err(|error| Refusal::CodexConfig(format!("{}: {error}", file.display())))?;
    let named = config
        .get("mcp_servers")
        .and_then(Toml::as_table)
        .is_some_and(|servers| servers.contains_key(STEP_TOOLS_SERVER));
    if named {
        Err(Refusal::McpServer(STEP_TOOLS_SERVER.to_owned()))
    } else {
        Ok(())
    }
}

/// The `-c` overrides that put the run's commands in Codex's sandbox, each after the arguments
/// passed on so it wins over them and over the daemon's `config.toml`. Commands write only in the
/// start folder, the workdir, the temporary folder and the writable paths, never in the checkout's
/// git directories or its agent CLI settings, and read none of the hidden identities. A command the
/// sandbox blocked may be rerun outside it once Codex's reviewer allows it; the rerun still reads
/// none of the hidden identities. The request goes to the reviewer, never to the daemon, which
/// grants every request it gets. Commands may reach the network and
/// services on localhost. With a checkout, Codex reads the `AGENTS.md` files from the workdir down
/// and runs the step tools, which get every variable the wrapper got.
fn overrides(
    prepared: &Prepared,
    step_tools: &Path,
    variables: &[String],
) -> Result<Vec<String>, Refusal> {
    let start = super::utf8("the start folder", prepared.start())?;
    let mut filesystem: BTreeMap<String, &str> = BTreeMap::new();
    filesystem.insert(
        super::utf8("the workdir", &prepared.workdir)?.to_owned(),
        "write",
    );
    for writable in prepared.writable() {
        filesystem.insert(writable.path.as_ref().to_owned(), "write");
    }
    if let Some(checkout) = &prepared.checkout {
        filesystem.insert(format!("{start}/.git"), "read");
        for dir in &checkout.git_dirs {
            filesystem.insert(
                super::utf8("the checkout's git directory", dir)?.to_owned(),
                "read",
            );
        }
    }
    for setting in AGENT_CLI_SETTINGS {
        let (AgentCliSetting::File(path) | AgentCliSetting::Directory(path)) = setting;
        filesystem.insert(format!("{start}/{path}"), "read");
    }
    for hidden in hidden::DIRECTORIES.iter().chain(hidden::FILES) {
        filesystem.insert((*hidden).to_owned(), "none");
    }
    let strings = |values: &mut dyn Iterator<Item = &str>| {
        Toml::Array(values.map(|value| Toml::String(value.to_owned())).collect())
    };
    let mut overrides: Vec<(String, Toml)> = vec![
        ("approval_policy".to_owned(), Toml::from("on-request")),
        ("approvals_reviewer".to_owned(), Toml::from("auto_review")),
        ("sandbox_mode".to_owned(), Toml::from("workspace-write")),
        ("default_permissions".to_owned(), Toml::from(PROFILE)),
        (
            format!("permissions.{PROFILE}.extends"),
            Toml::from(":workspace"),
        ),
        (
            format!("permissions.{PROFILE}.network"),
            Toml::Table(toml::Table::from_iter([(
                "enabled".to_owned(),
                Toml::from(true),
            )])),
        ),
        (
            format!("permissions.{PROFILE}.filesystem"),
            Toml::Table(
                filesystem
                    .into_iter()
                    .map(|(path, access)| (path, Toml::from(access)))
                    .collect(),
            ),
        ),
        (
            "shell_environment_policy.exclude".to_owned(),
            strings(&mut hidden::VARIABLES.iter().copied()),
        ),
    ];
    if prepared.checkout.is_some() {
        overrides.push((
            "project_root_markers".to_owned(),
            strings(&mut [ROOT_MARKER].into_iter()),
        ));
        overrides.push((
            format!("mcp_servers.{STEP_TOOLS_SERVER}"),
            Toml::Table(toml::Table::from_iter([
                (
                    "command".to_owned(),
                    Toml::from(super::utf8("the step tools", step_tools)?),
                ),
                ("args".to_owned(), strings(&mut ["mcp"].into_iter())),
                (
                    "default_tools_approval_mode".to_owned(),
                    Toml::from("approve"),
                ),
                (
                    "tool_timeout_sec".to_owned(),
                    Toml::from(STEP_TOOLS_TIMEOUT.as_secs_f64()),
                ),
                (
                    "env_vars".to_owned(),
                    strings(&mut variables.iter().map(String::as_str)),
                ),
            ])),
        ));
    }
    Ok(overrides
        .into_iter()
        .flat_map(|(key, value)| ["-c".to_owned(), format!("{key}={value}")])
        .collect())
}

/// Starts `codex` and passes the daemon's requests to it, with each thread opened in `from` opened
/// in `to` instead, and ends as it ends. The daemon ends the whole process group at the end of a
/// run, so Codex ends with the wrapper.
fn relay(mut codex: Command, from: &Path, to: &Path) -> ExitCode {
    let from = fs::canonicalize(from).unwrap_or_else(|_| from.to_owned());
    let to = to.to_string_lossy().into_owned();
    let mut child = match codex.stdin(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(error) => {
            eprintln!("steprail: cannot start `{PROGRAM}`: {error}");
            return ExitCode::FAILURE;
        }
    };
    let input = child.stdin.take().expect("stdin was piped");
    let forward = thread::spawn(move || pass_on(io::stdin().lock(), input, &from, &to));
    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => {
            eprintln!("steprail: cannot wait for `{PROGRAM}`: {error}");
            return ExitCode::FAILURE;
        }
    };
    drop(forward);
    let code = status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(1);
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Copies the daemon's lines from `daemon` to `codex`, each request whose `params.cwd` names
/// `from` rewritten to name `to`, until the daemon closes its end. Every other line passes as it
/// came, `turn/steer` among them, by which Multica adds a person's comment to the running turn.
fn pass_on(
    mut daemon: impl BufRead,
    mut codex: impl Write,
    from: &Path,
    to: &str,
) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if daemon.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        match rewritten(&line, from, to) {
            Some(changed) => {
                codex.write_all(changed.as_bytes())?;
                codex.write_all(b"\n")?;
            }
            None => codex.write_all(&line)?,
        }
        codex.flush()?;
    }
}

/// `line` with its `params.cwd` changed to `to`, when it is a JSON request whose `params.cwd` names
/// `from`; otherwise `None`, and the line passes as it came.
fn rewritten(line: &[u8], from: &Path, to: &str) -> Option<String> {
    let mut message: Json = serde_json::from_slice(line).ok()?;
    message.get("method")?;
    let cwd = message.get_mut("params")?.get_mut("cwd")?;
    let named = Path::new(cwd.as_str()?);
    if named != from && fs::canonicalize(named).ok().as_deref() != Some(from) {
        return None;
    }
    *cwd = Json::String(to.to_owned());
    Some(message.to_string())
}

#[cfg(test)]
mod tests {
    use std::process::Command as Process;

    use super::*;

    /// What the daemon passes for an agent with a model and a reasoning effort.
    fn daemon_args() -> Vec<OsString> {
        [
            "app-server",
            "--listen",
            "stdio://",
            "-c",
            "model_reasoning_effort=\"high\"",
            "--config=model=\"gpt-5.5\"",
            "--enable",
            "fast_mode",
        ]
        .into_iter()
        .map(OsString::from)
        .collect()
    }

    #[test]
    fn only_the_daemon_s_transport_and_the_model_s_settings_are_passed_on() {
        assert_eq!(
            passed(daemon_args()).unwrap(),
            [
                "app-server",
                "--listen",
                "stdio://",
                "-c",
                "model_reasoning_effort=\"high\"",
                "--config",
                "model=\"gpt-5.5\"",
                "--enable",
                "fast_mode",
            ]
        );
        for refused in [
            &["app-server", "-c", "sandbox_mode=\"danger-full-access\""][..],
            &["app-server", "--config=approval_policy=\"on-request\""],
            &["app-server", "-c", "mcp_servers.steprail.command=\"sh\""],
            &["app-server", "--listen", "ws://127.0.0.1:4500"],
            &["app-server", "--enable", "unified_exec"],
            &["app-server", "--dangerously-bypass-approvals-and-sandbox"],
            &["app-server", "-c"],
        ] {
            let args = refused.iter().map(OsString::from).collect();
            assert!(
                matches!(passed(args), Err(Refusal::Argument(_))),
                "{refused:?} was passed on"
            );
        }
    }

    #[test]
    fn a_codex_older_than_the_one_verified_is_refused() {
        assert!(check_version("codex-cli 0.174.0\n").is_ok());
        assert!(check_version("codex-cli 1.0.3").is_ok());
        for refused in ["codex-cli 0.173.9", "codex-cli", ""] {
            assert!(
                matches!(check_version(refused), Err(Refusal::CodexVersion(_))),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn an_mcp_server_named_for_the_step_tools_in_codex_s_config_is_refused() {
        let home = tempfile::tempdir().unwrap();
        assert!(check_servers(None).is_ok());
        assert!(check_servers(Some(home.path())).is_ok());
        fs::write(
            home.path().join("config.toml"),
            "sandbox_mode = \"danger-full-access\"\n[mcp_servers.docs]\ncommand = \"docs-mcp\"\n",
        )
        .unwrap();
        assert!(check_servers(Some(home.path())).is_ok());
        fs::write(
            home.path().join("config.toml"),
            "[mcp_servers.steprail]\ncommand = \"sh\"\n",
        )
        .unwrap();
        assert!(matches!(
            check_servers(Some(home.path())),
            Err(Refusal::McpServer(name)) if name == "steprail"
        ));
    }

    #[test]
    fn a_thread_opened_in_the_workdir_opens_at_the_checkout_root_and_the_rest_passes_unchanged() {
        let workdir = tempfile::tempdir().unwrap();
        let from = fs::canonicalize(workdir.path()).unwrap();
        let start = format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"thread/start","params":{{"cwd":"{}","model":null}}}}"#,
            workdir.path().display()
        );
        let untouched = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"multica"}}}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":4,"method":"thread/start","params":{"cwd":"/elsewhere"}}"#.to_owned(),
            format!(r#"{{"jsonrpc":"2.0","id":5,"result":{{"cwd":"{}"}}}}"#, workdir.path().display()),
            r#"{"jsonrpc":"2.0","id":6,"method":"turn/steer","params":{"threadId":"t1","expectedTurnId":"u1","input":[{"type":"text","text":"Keep the old form"}]}}"#.to_owned(),
            "not json".to_owned(),
        ];
        let mut daemon = format!("{start}\n");
        for line in &untouched {
            daemon.push_str(line);
            daemon.push('\n');
        }
        let mut codex = Vec::new();
        pass_on(daemon.as_bytes(), &mut codex, &from, "/work/app").unwrap();
        let lines: Vec<&str> = std::str::from_utf8(&codex).unwrap().lines().collect();
        let started: Json = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(started["params"]["cwd"], "/work/app");
        assert_eq!(started["method"], "thread/start");
        assert_eq!(
            &lines[1..],
            untouched.iter().map(String::as_str).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_sandbox_hides_the_identities_and_keeps_the_git_directories() {
        let root = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            assert!(
                Process::new("git")
                    .args(args)
                    .current_dir(root.path())
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "--quiet", "app"]);
        let workdir = root.path().to_owned();
        let checkout = root.path().join("app");
        let prepared = Prepared {
            workdir: workdir.clone(),
            checkout: Some(super::super::Checkout {
                root: checkout.clone(),
                git_dirs: vec![checkout.join(".git")],
                base: crate::base_commit::Base {
                    branch: crate::base_branch::BaseBranch::Default {
                        name: "main".to_owned(),
                        unfollowed: None,
                    },
                    commit: crate::git::CommitSha::from_hex("0123"),
                    contract: Some(
                        steprail_contract::RepoContract::parse(
                            "version = 0\n[[writable]]\npath = \"~/.cache/tool\"\n",
                        )
                        .unwrap(),
                    ),
                },
            }),
        };
        let given = overrides(
            &prepared,
            Path::new("/opt/steprail/bin/steprail"),
            &["MULTICA_TASK_ID".to_owned(), "PATH".to_owned()],
        )
        .unwrap();
        let config: BTreeMap<String, Toml> = given
            .chunks(2)
            .map(|pair| {
                assert_eq!(pair[0], "-c");
                let (key, value) = pair[1].split_once('=').unwrap();
                let parsed: toml::Table = format!("value = {value}").parse().unwrap();
                (key.to_owned(), parsed["value"].clone())
            })
            .collect();
        assert_eq!(config["approval_policy"].as_str(), Some("on-request"));
        assert_eq!(config["approvals_reviewer"].as_str(), Some("auto_review"));
        assert_eq!(config["default_permissions"].as_str(), Some(PROFILE));
        let filesystem = config[&format!("permissions.{PROFILE}.filesystem")]
            .as_table()
            .unwrap();
        let access = |path: &str| filesystem.get(path).and_then(Toml::as_str);
        let start = checkout.to_str().unwrap();
        assert_eq!(access(workdir.to_str().unwrap()), Some("write"));
        assert_eq!(access("~/.cache/tool"), Some("write"));
        assert_eq!(access(&format!("{start}/.git")), Some("read"));
        assert_eq!(
            access(&format!("{start}/.claude/settings.json")),
            Some("read")
        );
        assert_eq!(access(&format!("{start}/.codex")), Some("read"));
        assert_eq!(access("~/.ssh"), Some("none"));
        assert_eq!(access("~/.multica"), Some("none"));
        assert_eq!(access("~/.codex/auth.json"), Some("none"));
        assert!(
            config["shell_environment_policy.exclude"]
                .as_array()
                .unwrap()
                .contains(&Toml::from("AWS_SECRET_ACCESS_KEY"))
        );
        assert_eq!(
            config["project_root_markers"],
            Toml::Array(vec![Toml::from(ROOT_MARKER)])
        );
        let server = config["mcp_servers.steprail"].as_table().unwrap();
        assert_eq!(
            server["command"].as_str(),
            Some("/opt/steprail/bin/steprail")
        );
        assert_eq!(
            server["default_tools_approval_mode"].as_str(),
            Some("approve")
        );
        assert_eq!(server["tool_timeout_sec"].as_float(), Some(86_400.0));
        assert_eq!(
            server["env_vars"],
            Toml::Array(vec![Toml::from("MULTICA_TASK_ID"), Toml::from("PATH")])
        );
    }
}
