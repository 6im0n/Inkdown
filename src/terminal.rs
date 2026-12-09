//! ▶ button: open a terminal with a command preloaded at the prompt.
use std::path::Path;

/// Open the user's terminal in `cwd` with `cmd` typed at a bash prompt (runs on Enter).
pub fn run(_cmd: &str, _cwd: &Path) -> Result<(), String> {
    todo!()
}

/// $TERMINAL, else the first of ghostty, kgx, gnome-terminal found in PATH.
pub fn detect() -> Option<String> {
    todo!()
}

/// Full argv for `term`. Pure, so it is unit-tested.
pub fn argv(_term: &str, _cwd: &str, _cmd: &str) -> Vec<String> {
    todo!()
}
