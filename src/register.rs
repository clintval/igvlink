//! Register igvlink with the operating system as the handler of `igv://` links.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use anyhow::{Context, Result, bail};

use crate::igv::{home, which};
use crate::link::SCHEME;

/// The macOS bundle identifier of the handler app.
#[cfg(target_os = "macos")]
pub const BUNDLE_ID: &str = "io.github.clintval.igvlink";

/// The name of the Linux desktop entry for the handler.
pub const DESKTOP_FILE: &str = "igvlink.desktop";

#[cfg(target_os = "macos")]
const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/\
                          LaunchServices.framework/Support/lsregister";

/// Return the folder that holds the handler script and its log.
#[cfg(target_os = "macos")]
pub fn data_dir() -> PathBuf {
    home().join("Library/Application Support/igvlink")
}

/// Return the folder that holds the handler script and its log.
#[cfg(not(target_os = "macos"))]
pub fn data_dir() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share").join("igvlink")
}

/// Return the path of this igvlink that is most likely to survive upgrades.
///
/// Package managers such as Homebrew link a versioned binary into a stable folder on the `PATH`,
/// so the `PATH` entry is preferred over the resolved path of the running binary.
pub fn igvlink_path() -> Result<PathBuf> {
    let current = env::current_exe().context("Cannot find the igvlink binary")?;
    let resolved = fs::canonicalize(&current).unwrap_or_else(|_| current.clone());
    Ok(which("igvlink")
        .filter(|candidate| fs::canonicalize(candidate).is_ok_and(|path| path == resolved))
        .unwrap_or(current))
}

/// Quote a string for a POSIX shell.
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Write the shell script that the operating system runs with each link, and return its path.
///
/// The script keeps the `PATH` of the shell that registered it, since apps opened from a browser
/// get a minimal `PATH` that may not reach IGV.
pub fn write_handler(folder: &Path, igvlink: &Path) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let handler = folder.join("igv-handler");
    let log = folder.join("igvlink.log");
    let path = env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    let script = format!(
        "#!/bin/sh\nexport PATH={}\nexec {} open --notify \"$1\" >>{} 2>&1\n",
        sh_quote(&path),
        sh_quote(&igvlink.display().to_string()),
        sh_quote(&log.display().to_string()),
    );
    fs::write(&handler, script)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&handler, fs::Permissions::from_mode(0o755))?;
    }
    Ok(handler)
}

/// Run a command quietly, and fail with its name and standard error if it does not succeed.
fn run(command: &mut Command) -> Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .with_context(|| format!("Cannot run {program}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("{program} failed with {}: {}", output.status, stderr.trim());
    }
    Ok(())
}

/// The `AppleScript` of the macOS handler app, which passes each link to the handler script.
#[cfg(target_os = "macos")]
fn applescript(handler: &Path) -> String {
    let escaped = handler
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!(
        "on open location theURL\n\
         \tdo shell script quoted form of \"{escaped}\" & \" \" & quoted form of theURL \
         & \" > /dev/null 2>&1 &\"\n\
         end open location\n\
         \n\
         on run\n\
         \tdisplay dialog \"igvlink opens igv:// links in IGV. Run igvlink unregister to remove \
         it.\" buttons {{\"OK\"}} default button \"OK\" with title \"igvlink\"\n\
         end run\n"
    )
}

/// Build a small app that receives `igv://` links on macOS, and return its path.
///
/// When `activate` is set, the app is registered with Launch Services and made the default
/// handler of the scheme.
#[cfg(target_os = "macos")]
pub fn register_macos(
    apps: &Path,
    folder: &Path,
    igvlink: &Path,
    activate: bool,
) -> Result<PathBuf> {
    let handler = write_handler(folder, igvlink)?;
    let app = apps.join("igvlink.app");
    fs::create_dir_all(apps)?;
    if app.exists() {
        fs::remove_dir_all(&app)?;
    }
    let script = folder.join("igvlink.applescript");
    fs::write(&script, applescript(&handler))?;
    run(Command::new("osacompile").arg("-o").arg(&app).arg(&script))?;
    let info = app.join("Contents/Info.plist");
    let url_types =
        format!(r#"[{{"CFBundleURLName":"IGV link","CFBundleURLSchemes":["{SCHEME}"]}}]"#);
    for edit in [
        ["CFBundleIdentifier", "-string", BUNDLE_ID],
        ["CFBundleName", "-string", "igvlink"],
        ["CFBundleURLTypes", "-json", &url_types],
        ["LSUIElement", "-bool", "YES"],
    ] {
        run(Command::new("plutil").arg("-replace").args(edit).arg(&info))?;
    }
    run(Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app))?;
    if activate {
        run(Command::new(LSREGISTER).arg("-f").arg(&app))?;
        let set_default = format!(
            "ObjC.import('CoreServices'); \
             $.LSSetDefaultHandlerForURLScheme($('{SCHEME}'), $('{BUNDLE_ID}'));"
        );
        let _ = Command::new("osascript")
            .args(["-l", "JavaScript", "-e", &set_default])
            .output();
    }
    Ok(app)
}

/// Remove the macOS handler app and its script.
#[cfg(target_os = "macos")]
pub fn unregister_macos(apps: &Path, folder: &Path) -> Result<()> {
    let app = apps.join("igvlink.app");
    if app.exists() {
        let _ = Command::new(LSREGISTER).arg("-u").arg(&app).output();
        fs::remove_dir_all(&app)?;
    }
    remove_dir(folder)
}

/// Remove a folder, succeeding when it does not exist.
fn remove_dir(folder: &Path) -> Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Write a desktop entry that receives `igv://` links on Linux, and return its path.
///
/// When `activate` is set, the entry is made the default handler of the scheme with `xdg-mime`.
pub fn register_linux(
    applications: &Path,
    folder: &Path,
    igvlink: &Path,
    activate: bool,
) -> Result<PathBuf> {
    let handler = write_handler(folder, igvlink)?;
    let escaped: String = handler
        .display()
        .to_string()
        .chars()
        .flat_map(|c| {
            let escape = matches!(c, '"' | '`' | '$' | '\\').then_some('\\');
            escape.into_iter().chain(std::iter::once(c))
        })
        .collect();
    fs::create_dir_all(applications)?;
    let entry = applications.join(DESKTOP_FILE);
    fs::write(
        &entry,
        format!(
            "[Desktop Entry]\nType=Application\nName=igvlink\nComment=Open igv:// links in IGV\n\
             Exec=\"{escaped}\" %u\nTerminal=false\nNoDisplay=true\n\
             MimeType=x-scheme-handler/{SCHEME};\n"
        ),
    )?;
    if activate {
        if which("update-desktop-database").is_some() {
            let _ = Command::new("update-desktop-database")
                .arg(applications)
                .status();
        }
        if which("xdg-mime").is_none() {
            bail!(
                "Wrote {}, but xdg-mime is missing, so it is not the default handler",
                entry.display()
            );
        }
        run(Command::new("xdg-mime").args([
            "default",
            DESKTOP_FILE,
            &format!("x-scheme-handler/{SCHEME}"),
        ]))?;
    }
    Ok(entry)
}

/// Remove the Linux desktop entry, its script, and its default-handler association.
pub fn unregister_linux(applications: &Path, folder: &Path, mimeapps: &Path) -> Result<()> {
    let entry = applications.join(DESKTOP_FILE);
    if entry.exists() {
        fs::remove_file(entry)?;
    }
    remove_dir(folder)?;
    if let Ok(text) = fs::read_to_string(mimeapps) {
        let association = format!("x-scheme-handler/{SCHEME}={DESKTOP_FILE}");
        let kept: String = text
            .split_inclusive('\n')
            .filter(|line| line.trim() != association)
            .collect();
        fs::write(mimeapps, kept)?;
    }
    Ok(())
}

/// Register the handler for the current user in the Windows registry, and return its command.
#[cfg(windows)]
pub fn register_windows(igvlink: &Path) -> Result<String> {
    let root = format!(r"HKCU\Software\Classes\{SCHEME}");
    let command = format!(r#""{}" open --notify "%1""#, igvlink.display());
    run(Command::new("reg").args(["add", &root, "/ve", "/d", "URL:IGV link", "/f"]))?;
    run(Command::new("reg").args(["add", &root, "/v", "URL Protocol", "/d", "", "/f"]))?;
    let key = format!(r"{root}\shell\open\command");
    run(Command::new("reg").args(["add", &key, "/ve", "/d", &command, "/f"]))?;
    Ok(command)
}

/// Remove the handler from the Windows registry.
#[cfg(windows)]
pub fn unregister_windows() -> Result<()> {
    let _ = Command::new("reg")
        .args(["delete", &format!(r"HKCU\Software\Classes\{SCHEME}"), "/f"])
        .output()?;
    Ok(())
}

/// Return the folder an XDG base directory variable sets, or `fallback` under the home folder.
#[cfg(not(target_os = "macos"))]
fn xdg_dir(variable: &str, fallback: &str) -> PathBuf {
    env::var_os(variable)
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| home().join(fallback), PathBuf::from)
}

/// Register igvlink as the handler of `igv://` links for the current user, and say where.
pub fn register() -> Result<String> {
    let igvlink = igvlink_path()?;
    #[cfg(target_os = "macos")]
    let registered = register_macos(&home().join("Applications"), &data_dir(), &igvlink, true)?
        .display()
        .to_string();
    #[cfg(windows)]
    let registered = register_windows(&igvlink)?;
    #[cfg(not(any(target_os = "macos", windows)))]
    let registered = {
        let applications = xdg_dir("XDG_DATA_HOME", ".local/share").join("applications");
        register_linux(&applications, &data_dir(), &igvlink, true)?
            .display()
            .to_string()
    };
    Ok(format!(
        "Registered {registered} as the handler of {SCHEME}:// links"
    ))
}

/// Remove igvlink as the handler of `igv://` links for the current user.
pub fn unregister() -> Result<String> {
    #[cfg(target_os = "macos")]
    unregister_macos(&home().join("Applications"), &data_dir())?;
    #[cfg(windows)]
    unregister_windows()?;
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let applications = xdg_dir("XDG_DATA_HOME", ".local/share").join("applications");
        let mimeapps = xdg_dir("XDG_CONFIG_HOME", ".config").join("mimeapps.list");
        unregister_linux(&applications, &data_dir(), &mimeapps)?;
    }
    Ok(format!("Removed the handler of {SCHEME}:// links"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn quotes_for_the_shell() {
        assert_eq!(sh_quote("it's here"), r"'it'\''s here'");
    }

    #[test]
    fn writes_the_handler_script() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("data dir");
        let handler = write_handler(&folder, Path::new("/opt/my tools/igvlink")).unwrap();
        let script = fs::read_to_string(&handler).unwrap();
        assert!(script.starts_with("#!/bin/sh\nexport PATH='"));
        assert!(script.ends_with(&format!(
            "exec '/opt/my tools/igvlink' open --notify \"$1\" >>'{}/igvlink.log' 2>&1\n",
            folder.display()
        )));
    }

    #[test]
    fn registers_and_unregisters_on_linux() {
        let dir = tempfile::tempdir().unwrap();
        let applications = dir.path().join("applications");
        let folder = dir.path().join("igvlink");
        let entry =
            register_linux(&applications, &folder, Path::new("/bin/igvlink"), false).unwrap();
        let text = fs::read_to_string(&entry).unwrap();
        assert!(text.contains(&format!("Exec=\"{}/igv-handler\" %u\n", folder.display())));
        assert!(text.contains("MimeType=x-scheme-handler/igv;\n"));

        let mimeapps = dir.path().join("mimeapps.list");
        fs::write(
            &mimeapps,
            "[Default Applications]\nx-scheme-handler/igv=igvlink.desktop\ntext/html=firefox.desktop\n",
        )
        .unwrap();
        unregister_linux(&applications, &folder, &mimeapps).unwrap();
        assert!(!entry.exists());
        assert!(!folder.exists());
        assert_eq!(
            fs::read_to_string(&mimeapps).unwrap(),
            "[Default Applications]\ntext/html=firefox.desktop\n"
        );
        unregister_linux(&applications, &folder, &dir.path().join("missing")).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn registers_and_unregisters_on_macos() {
        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("Applications");
        let folder = dir.path().join("igvlink");
        let app = register_macos(&apps, &folder, Path::new("/bin/igvlink"), false).unwrap();
        let info = app.join("Contents/Info.plist");
        let read = |key: &str| {
            let output = Command::new("plutil")
                .args(["-extract", key, "raw", "-o", "-"])
                .arg(&info)
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap().trim().to_string()
        };
        assert_eq!(read("CFBundleIdentifier"), BUNDLE_ID);
        assert_eq!(read("CFBundleURLTypes.0.CFBundleURLSchemes.0"), "igv");
        run(Command::new("codesign")
            .args(["--verify", "--strict"])
            .arg(&app))
        .unwrap();
        assert_eq!(
            register_macos(&apps, &folder, Path::new("/bin/igvlink"), false).unwrap(),
            app
        );
        unregister_macos(&apps, &folder).unwrap();
        assert!(!app.exists());
        assert!(!folder.exists());
    }
}
