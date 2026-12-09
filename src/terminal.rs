//! ▶ button: open a terminal with a command preloaded at the prompt.
use gtk::{gio, glib};
use std::ffi::OsStr;
use std::path::Path;

/// Gets the command as `$1`, so it is never spliced into shell text.
/// The traps keep the window open in the user's shell after Ctrl+C or `exit`,
/// and `-r` keeps backslashes typed at the prompt intact.
const SCRIPT: &str = r#"trap 'exec "${SHELL:-bash}" -i' EXIT; trap 'echo; exit' INT
if [[ $1 == *$'\n'* ]]; then printf '%s\n' "$1"; read -rp '[Enter] run · Ctrl+C cancel ' && eval "$1"
else read -rei "$1" -p '$ ' c && eval "$c"; fi"#;

/// Open the user's terminal in `cwd` (absolute) with `cmd` typed at a bash prompt (runs on Enter).
pub fn run(cmd: &str, cwd: &Path) -> Result<(), String> {
    let term = detect().ok_or("No terminal found")?;
    // Code blocks end with a newline, which would send one-liners down the multi-line path.
    let argv = argv(&term, &cwd.to_string_lossy(), cmd.trim_end_matches(['\r', '\n']));
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
    launcher.set_cwd(cwd);
    let argv: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
    launcher.spawn(&argv).map(drop).map_err(|e| e.to_string())
}

/// $TERMINAL, else the first of ghostty, kgx, gnome-terminal found in PATH.
pub fn detect() -> Option<String> {
    // shortcut: a $TERMINAL with arguments ("foot -o x") isn't split; split it if someone asks.
    std::env::var("TERMINAL").ok().filter(|t| !t.is_empty()).or_else(|| {
        ["ghostty", "kgx", "gnome-terminal"]
            .into_iter()
            .find_map(glib::find_program_in_path)
            .map(|p| p.to_string_lossy().into_owned())
    })
}

/// Full argv for `term`. Pure, so it is unit-tested.
pub fn argv(term: &str, cwd: &str, cmd: &str) -> Vec<String> {
    let name = Path::new(term).file_name().and_then(OsStr::to_str);
    let wd = format!("--working-directory={cwd}");
    let mut v = vec![term.to_owned()];
    match name {
        // ghostty's -e passes the argv through without a shell and must come last.
        Some("ghostty") => v.extend([wd, "-e".into()]),
        Some("kgx" | "gnome-terminal") => v.extend([wd, "--".into()]),
        _ => v.push("-e".into()),
    }
    v.extend(["bash", "-c", SCRIPT, "inkdown", cmd].map(String::from));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn tail(cmd: &str) -> Vec<String> {
        ["bash", "-c", SCRIPT, "inkdown", cmd].map(String::from).to_vec()
    }

    fn head(v: &[String]) -> Vec<&str> {
        v[..v.len() - 5].iter().map(String::as_str).collect()
    }

    #[test]
    fn argv_per_terminal() {
        let wd = "--working-directory=/d";
        for (term, want) in [
            ("ghostty", vec!["ghostty", wd, "-e"]),
            ("/usr/bin/kgx", vec!["/usr/bin/kgx", wd, "--"]),
            ("gnome-terminal", vec!["gnome-terminal", wd, "--"]),
            ("/usr/bin/xterm", vec!["/usr/bin/xterm", "-e"]),
        ] {
            let v = argv(term, "/d", "ls");
            assert_eq!(head(&v), want, "{term}");
            assert_eq!(v[v.len() - 5..], tail("ls"), "{term}");
        }
    }

    #[test]
    fn cmd_is_one_untouched_element() {
        let cmd = "echo \"$HOME\" 'a b'; rm -rf x\n`id` $(id) \\ && true";
        assert_eq!(argv("kgx", "/d", cmd).last().unwrap(), cmd);
    }

    #[test]
    fn script_parses() {
        assert!(Command::new("bash").args(["-n", "-c", SCRIPT]).status().unwrap().success());
    }

    // stdin is a pipe, so `read -e` skips readline and reads the line we feed it.
    fn exec(cmd: &str, stdin: &str) -> String {
        let mut child = Command::new("bash")
            .args(["-c", SCRIPT, "inkdown", cmd])
            // From PATH: Nix builds have no /bin/true.
            .env("SHELL", "true")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn multi_line_runs_on_enter() {
        let out = exec("echo a\necho b", "\n");
        assert!(out.contains("a\n") && out.contains("b\n"), "{out}");
    }

    #[test]
    fn single_line_keeps_backslashes() {
        assert_eq!(exec("ignored", "echo 'a\\b'\n"), "a\\b\n");
    }
}
