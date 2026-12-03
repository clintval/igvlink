//! Find, start, and talk to IGV desktop over its batch port.
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use anyhow::{Context, Result, bail};

use crate::link::{to_launch_args, to_port_paths};

/// The port IGV listens on unless its preferences say otherwise.
pub const DEFAULT_PORT: u16 = 60151;

/// Return the port IGV listens on.
///
/// The `IGVLINK_PORT` environment variable wins, then `PORT_NUMBER` in IGV's preferences file,
/// which is `~/igv/prefs.properties` when `prefs` is `None`.
pub fn igv_port(prefs: Option<&Path>) -> u16 {
    if let Some(port) = env::var("IGVLINK_PORT")
        .ok()
        .and_then(|port| port.trim().parse().ok())
    {
        return port;
    }
    let default_prefs = home().join("igv").join("prefs.properties");
    let Ok(text) = fs::read(prefs.unwrap_or(&default_prefs)) else {
        return DEFAULT_PORT;
    };
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == "PORT_NUMBER")
        .and_then(|(_, value)| value.trim().parse().ok())
        .unwrap_or(DEFAULT_PORT)
}

/// Return the user's home directory.
pub fn home() -> PathBuf {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// Send a GET request for `path` to IGV on `port`, and return the response body.
///
/// IGV answers `204 No Content` on success and `200` with a message otherwise, so an empty body
/// means the request succeeded. IGV closes the connection without answering when a request fails
/// inside it, which is an `UnexpectedEof` error.
pub fn request(port: u16, path: &str, timeout: Duration) -> std::io::Result<String> {
    exchange(connect(port, timeout)?, port, path, timeout)
}

/// Connect to IGV's batch port.
fn connect(port: u16, timeout: Duration) -> std::io::Result<TcpStream> {
    TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout)
}

/// Send a GET request for `path` over a connection to IGV, and return the response body.
fn exchange(
    mut stream: TcpStream,
    port: u16,
    path: &str,
    timeout: Duration,
) -> std::io::Result<String> {
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )?;
    let mut response = Vec::new();
    match stream.read_to_end(&mut response) {
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ) => {}
        result => {
            let _ = result?;
        }
    }
    let response = String::from_utf8_lossy(&response);
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    let status = head.split_whitespace().nth(1).unwrap_or("");
    if !head.starts_with("HTTP/") || !status.starts_with('2') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "IGV closed the connection without answering",
        ));
    }
    Ok(body.trim().to_string())
}

/// Wait up to `timeout` for IGV to finish loading a genome.
///
/// IGV opens its port before its startup genome loads, and a `goto` that arrives first crashes the
/// thread that serves the port. A genome IGV does not list has no path, so this gives up quietly.
fn wait_for_genome(port: u16, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let genome = request(
            port,
            "/execute?command=currentGenomePath",
            Duration::from_secs(5),
        );
        if genome.is_ok_and(|path| !path.is_empty()) {
            return;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// The state of IGV's batch port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortState {
    /// IGV answers requests.
    Answering,
    /// Nothing listens on the port, so IGV is not running or its port is off.
    Closed,
    /// Something accepts connections but does not answer, as IGV does after an internal error.
    Stuck,
}

/// Find out whether IGV answers on `port`, waiting up to `timeout` for an answer.
pub fn probe(port: u16, timeout: Duration) -> PortState {
    let Ok(stream) = connect(port, timeout) else {
        return PortState::Closed;
    };
    match exchange(stream, port, "/ping", timeout) {
        Ok(_) => PortState::Answering,
        Err(_) => PortState::Stuck,
    }
}

/// Return whether IGV answers on `port`.
pub fn is_running(port: u16) -> bool {
    probe(port, Duration::from_secs(3)) == PortState::Answering
}

/// Return the command that starts IGV with `args`.
///
/// The `IGVLINK_IGV` environment variable wins, run through the shell, then the most recently
/// installed `IGV*.app` on macOS, then `igv` on the `PATH`.
pub fn launch_command(args: &[String]) -> Result<Command> {
    if let Some(command) = env::var("IGVLINK_IGV")
        .ok()
        .filter(|c| !c.trim().is_empty())
    {
        return Ok(shell(&command, args));
    }
    #[cfg(target_os = "macos")]
    if let Some(app) = newest_app(&[PathBuf::from("/Applications"), home().join("Applications")]) {
        let mut command = Command::new("open");
        let _ = command.arg("-a").arg(app);
        if !args.is_empty() {
            let _ = command.arg("--args").args(args);
        }
        return Ok(command);
    }
    match which("igv") {
        Some(igv) => {
            let mut command = Command::new(igv);
            let _ = command.args(args);
            Ok(command)
        }
        None => {
            bail!("Cannot find IGV: install it, or set IGVLINK_IGV to the command that starts it")
        }
    }
}

/// Return a command that runs `line` through the platform's shell, followed by `args`.
fn shell(line: &str, args: &[String]) -> Command {
    #[cfg(windows)]
    let command = {
        let mut command = Command::new("cmd");
        let quoted: Vec<String> = args.iter().map(|a| format!("\"{a}\"")).collect();
        let _ = command.args(["/C", &format!("{line} {}", quoted.join(" "))]);
        command
    };
    #[cfg(not(windows))]
    let command = {
        let mut command = Command::new("/bin/sh");
        // The arguments reach the line as "$@", so the shell never parses them.
        let _ = command
            .args(["-c", &format!("exec {line} \"$@\""), "igvlink"])
            .args(args);
        command
    };
    command
}

/// Return the most recently modified `IGV*.app` bundle in the folders.
#[cfg(target_os = "macos")]
fn newest_app(folders: &[PathBuf]) -> Option<PathBuf> {
    folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            let path = entry.path();
            let is_app = path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
            is_app && entry.file_name().to_string_lossy().starts_with("IGV")
        })
        .max_by_key(|entry| entry.metadata().and_then(|m| m.modified()).ok())
        .map(|entry| entry.path())
}

/// Return the first executable called `name` on the `PATH`.
pub fn which(name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let names: Vec<String> = ["exe", "bat", "cmd"]
        .iter()
        .map(|ext| format!("{name}.{ext}"))
        .collect();
    #[cfg(not(windows))]
    let names = [name.to_string()];
    env::split_paths(&env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| is_executable(path))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Start IGV with `args` in the background, detached from this process.
pub fn launch(args: &[String]) -> Result<()> {
    let mut command = launch_command(args)?;
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let _ = command.process_group(0);
    }
    let _ = command.spawn().context("Cannot start IGV")?;
    Ok(())
}

/// Wait for IGV to answer on `port`, failing after `timeout`.
pub fn wait_until_running(port: u16, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while !is_running(port) {
        if Instant::now() > deadline {
            bail!(
                "IGV did not answer on port {port} within {} seconds; check that \
                 View > Preferences > Advanced > Enable port is on",
                timeout.as_secs()
            );
        }
        thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// Carry out an `igv://` link in IGV desktop, starting IGV first if `start` is set and IGV is not
/// running, and return IGV's response, which is empty when it has nothing to report.
pub fn open_link(link: &str, start: bool, timeout: Duration) -> Result<String> {
    let port = igv_port(None);
    let paths = to_port_paths(link)?;
    match probe(port, Duration::from_secs(3)) {
        PortState::Answering => {}
        PortState::Stuck => bail!(
            "IGV is running but does not answer on port {port}, which happens after an internal \
             error in IGV; quit IGV and try again"
        ),
        PortState::Closed if !start => bail!("IGV is not running on port {port}"),
        PortState::Closed => {
            // IGV undoes a link sent while its startup genome loads, so pass it at launch instead.
            if let Some(args) = to_launch_args(link) {
                launch(&args)?;
                wait_until_running(port, timeout)?;
                bring_to_front(port);
                return Ok(String::new());
            }
            launch(&[])?;
            wait_until_running(port, timeout)?;
            wait_for_genome(port, timeout.min(Duration::from_secs(30)));
        }
    }
    let mut response = String::new();
    for path in paths {
        response = send(port, &path, link, timeout)?;
    }
    bring_to_front(port);
    Ok(response)
}

/// Make the app listening on `port` the active app, since macOS keeps IGV behind the browser.
#[cfg(target_os = "macos")]
fn bring_to_front(port: u16) {
    let Ok(output) = Command::new("/usr/sbin/lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
        .output()
    else {
        return;
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some(pid) = stdout
        .lines()
        .find_map(|line| line.trim().parse::<u32>().ok())
    else {
        return;
    };
    let script = format!(
        "ObjC.import('AppKit'); \
         $.NSRunningApplication.runningApplicationWithProcessIdentifier({pid}) \
         .activateWithOptions($.NSApplicationActivateAllWindows);"
    );
    let _ = Command::new("osascript")
        .args(["-l", "JavaScript", "-e", &script])
        .output();
}

#[cfg(not(target_os = "macos"))]
fn bring_to_front(_port: u16) {}

/// Send one request of a link to IGV, and fail with an explanation if IGV does not carry it out.
fn send(port: u16, path: &str, link: &str, timeout: Duration) -> Result<String> {
    let response = request(port, path, timeout).map_err(|error| {
        if error.kind() == std::io::ErrorKind::UnexpectedEof {
            anyhow::anyhow!(
                "IGV hit an internal error carrying out {link}; if later links do nothing, quit \
                 IGV and try again"
            )
        } else {
            anyhow::Error::new(error).context(format!("IGV did not carry out {link}"))
        }
    })?;
    if response.to_ascii_lowercase().starts_with("error") {
        bail!("{response}");
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn passes_launch_args_through_the_shell_untouched() {
        let args = vec![
            "--locus".to_string(),
            "chr1:1-9 TP53".to_string(),
            "a'b $HOME.bam".to_string(),
        ];
        let output = shell("printf '%s|'", &args).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "--locus|chr1:1-9 TP53|a'b $HOME.bam|"
        );
    }

    #[test]
    fn reads_the_port_from_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("prefs.properties");
        fs::write(&prefs, "SAM.SHOW_SOFT_CLIPPED=true\nPORT_NUMBER = 60200\n").unwrap();
        if env::var_os("IGVLINK_PORT").is_none() {
            assert_eq!(igv_port(Some(&prefs)), 60200);
        }
        fs::write(&prefs, "PORT_NUMBER=nope\n").unwrap();
        if env::var_os("IGVLINK_PORT").is_none() {
            assert_eq!(igv_port(Some(&prefs)), DEFAULT_PORT);
            assert_eq!(igv_port(Some(&dir.path().join("missing"))), DEFAULT_PORT);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_the_newest_app() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(newest_app(&[dir.path().to_path_buf()]), None);
        fs::create_dir(dir.path().join("IGV_2.18.0.app")).unwrap();
        thread::sleep(Duration::from_millis(20));
        fs::create_dir(dir.path().join("IGV_2.19.8.app")).unwrap();
        fs::create_dir(dir.path().join("Other.app")).unwrap();
        assert_eq!(
            newest_app(&[dir.path().to_path_buf(), dir.path().join("missing")]),
            Some(dir.path().join("IGV_2.19.8.app"))
        );
    }

    /// Answer each connection on a fresh port with the next of `replies`, where `None` closes the
    /// connection without answering.
    fn serve(replies: Vec<Option<&'static str>>) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for (reply, stream) in replies.into_iter().zip(listener.incoming()) {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    let read = stream.read(&mut buffer).unwrap();
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..read]);
                }
                if let Some(reply) = reply {
                    stream.write_all(reply.as_bytes()).unwrap();
                }
                // Closing with unread data resets the connection on Windows and drops the reply.
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let _ = stream.read_to_end(&mut request);
            }
        });
        port
    }

    #[test]
    fn fails_when_igv_closes_without_answering() {
        let port = serve(vec![None]);
        let error = request(port, "/goto?locus=TP53", Duration::from_secs(5)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn probes_the_port() {
        let answering = serve(vec![Some("HTTP/1.1 204 No Content\r\n\r\n")]);
        assert_eq!(
            probe(answering, Duration::from_secs(5)),
            PortState::Answering
        );
        let stuck = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = stuck.local_addr().unwrap().port();
        assert_eq!(probe(port, Duration::from_millis(300)), PortState::Stuck);
        assert_eq!(probe(1, Duration::from_millis(300)), PortState::Closed);
    }

    #[test]
    fn waits_for_a_genome() {
        let reply = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nhg38";
        let port = serve(vec![Some("HTTP/1.1 200 OK\r\n\r\n"), Some(reply)]);
        let started = Instant::now();
        wait_for_genome(port, Duration::from_secs(10));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn times_out_waiting() {
        let error = wait_until_running(1, Duration::ZERO).unwrap_err();
        assert!(error.to_string().contains("did not answer"));
    }
}
