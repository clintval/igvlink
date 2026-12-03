//! Drive the igvlink binary against a stand-in for IGV's batch port.
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use predicates::prelude::*;

/// Serve IGV-like answers: `/ping` succeeds and other paths get `reply`. Returns a channel of
/// the request lines received.
fn fake_igv(listener: TcpListener, reply: &'static str) -> Receiver<String> {
    let (sender, receiver) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            for line in lines.by_ref() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let body = if request.starts_with("GET /ping ") {
                ""
            } else if request.contains("currentGenomePath") {
                "/genomes/hg38.json"
            } else {
                reply
            };
            let status = if body.is_empty() {
                "204 No Content"
            } else {
                "200 OK"
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            let _ = sender.send(request);
        }
    });
    receiver
}

fn listen() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

fn unused_port() -> u16 {
    listen().1
}

fn igvlink(port: u16) -> Command {
    let mut command = Command::cargo_bin("igvlink").unwrap();
    let _ = command
        .env("IGVLINK_PORT", port.to_string())
        .env_remove("IGVLINK_IGV");
    command
}

#[test]
fn opens_a_link() {
    let (listener, port) = listen();
    let requests = fake_igv(listener, "");
    let _ = igvlink(port)
        .args(["open", "igv://goto?locus=TP53"])
        .assert()
        .success()
        .stdout(predicate::str::ends_with("igv://goto?locus=TP53 OK\n"));
    let received: Vec<String> = requests.try_iter().collect();
    assert_eq!(
        received,
        ["GET /ping HTTP/1.1", "GET /goto?locus=TP53 HTTP/1.1"]
    );
}

#[test]
fn reports_igv_errors() {
    let (listener, port) = listen();
    let _requests = fake_igv(listener, "ERROR Unknown command: /goto");
    let _ = igvlink(port)
        .args(["open", "igv://goto?locus=TP53"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("failed: ERROR Unknown command"));
}

#[test]
fn refuses_unsafe_links_without_contacting_igv() {
    let (listener, port) = listen();
    let requests = fake_igv(listener, "");
    let _ = igvlink(port)
        .args(["open", "igv://execute?command=saveSession%20/tmp/x.xml"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Refusing to run the IGV batch command",
        ));
    assert_eq!(requests.try_iter().count(), 0);
}

#[test]
fn does_not_start_igv_when_told_not_to() {
    let port = unused_port();
    let _ = igvlink(port)
        .args(["open", "--no-start", "igv://goto?locus=TP53"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(format!(
            "IGV is not running on port {port}"
        )));
}

#[cfg(unix)]
#[test]
fn starts_igv_and_waits_for_its_port() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let port = unused_port();
    let waiter = {
        let marker = marker.clone();
        thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !marker.exists() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(50));
            }
            let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
            fake_igv(listener, "")
        })
    };
    let _ = igvlink(port)
        .env("IGVLINK_IGV", format!("touch '{}'", marker.display()))
        .args(["open", "--timeout", "20", "igv://load?genome=hg38"])
        .assert()
        .success();
    let requests = waiter.join().unwrap();
    assert!(
        requests
            .try_iter()
            .any(|request| request == "GET /load?genome=hg38 HTTP/1.1")
    );
}

#[test]
fn reports_a_missing_igv() {
    let port = unused_port();
    let _ = igvlink(port)
        .env("IGVLINK_IGV", "/definitely/not/igv")
        .args(["open", "--timeout", "1", "igv://goto?locus=TP53"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("did not answer")
                .or(predicate::str::contains("Cannot start IGV")),
        );
}

#[test]
fn prints_the_port_url() {
    let _ = igvlink(60151)
        .args(["open", "--dry-run", "igv://goto?locus=TP53"])
        .assert()
        .success()
        .stdout("http://127.0.0.1:60151/goto?locus=TP53\n");
    let _ = igvlink(60151)
        .args(["open", "--dry-run", "https://igv.org"])
        .assert()
        .failure()
        .stderr("igvlink: Not an igv:// link: https://igv.org\n");
}

#[test]
fn builds_links() {
    let _ = igvlink(60151)
        .args([
            "link",
            "https://x.org/a.bam",
            "--genome",
            "hg38",
            "--locus",
            "TP53",
        ])
        .assert()
        .success()
        .stdout("igv://load?file=https%3A%2F%2Fx.org%2Fa.bam&genome=hg38&locus=TP53\n");
    let _ = igvlink(60151)
        .arg("link")
        .assert()
        .failure()
        .stderr(predicate::str::contains("at least one"));
    let _ = igvlink(60151)
        .args(["link", "--web", "--locus", "TP53"])
        .assert()
        .success()
        .stdout("https://clintval.github.io/igvlink/#igv://goto?locus=TP53\n");
    let _ = igvlink(60151)
        .args(["link", "register"])
        .assert()
        .success()
        .stdout("igv://load?file=register\n")
        .stderr(predicate::str::contains(
            "register is not a URL or an existing local file",
        ));
}

#[cfg(unix)]
#[test]
fn the_handler_script_logs_what_it_did() {
    let (listener, port) = listen();
    let _requests = fake_igv(listener, "");
    let dir = tempfile::tempdir().unwrap();
    let binary = assert_cmd::cargo::cargo_bin("igvlink");
    let handler = igvlink::register::write_handler(dir.path(), Path::new(&binary)).unwrap();
    let status = std::process::Command::new(&handler)
        .arg("igv://goto?locus=EGFR")
        .env("IGVLINK_PORT", port.to_string())
        .status()
        .unwrap();
    assert!(status.success());
    let log = std::fs::read_to_string(dir.path().join("igvlink.log")).unwrap();
    assert!(log.ends_with("igv://goto?locus=EGFR OK\n"), "{log}");
}

#[test]
fn help_ends_with_the_license_footer() {
    for args in [
        &["--help"][..],
        &["-h"],
        &["open", "--help"],
        &["link", "-h"],
    ] {
        let _ = igvlink(60151)
            .env("NO_COLOR", "1")
            .args(args)
            .assert()
            .success()
            .stdout(predicate::str::ends_with(
                "MIT License 2026 · Clint Valentine\n",
            ));
    }
}

#[test]
fn help_opens_and_closes_in_magenta() {
    let output = igvlink(60151)
        .env_remove("NO_COLOR")
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(
        help.starts_with("\x1b[35mMagically open igv:// links"),
        "{help}"
    );
    assert!(
        help.ends_with("\x1b[35mMIT License 2026 · Clint Valentine\x1b[0m\n"),
        "{help}"
    );
}
