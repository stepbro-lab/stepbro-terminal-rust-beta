use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("STEPBRO_DATA") {
        return PathBuf::from(dir);
    }
    let home = home_dir();
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/stepbro terminal native")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home).join("stepbro-terminal-native")
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config")).join("stepbro-terminal-native")
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// A program to run in the background, without a console window flashing up on Windows.
pub fn command(program: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    #[cfg(not(windows))]
    let _ = &mut cmd;
    cmd
}
