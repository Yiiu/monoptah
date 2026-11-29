use crate::process;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const FIXTURE: &str = "process::windows_tree::tests::reclaude_process_fixture";
const ROLE: &str = "MONOCODE_TEST_RECLAUDE_ROLE";
const LABEL: &str = "MONOCODE_TEST_RECLAUDE_CLIENT";

fn spawn(dir: &Path, exe: &str, role: &str, label: &str) -> Child {
    let mut command = Command::new(dir.join(exe));
    command
        .args(["--exact", FIXTURE, "--nocapture"])
        .env(ROLE, role)
        .env(LABEL, label)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    process::configure_child(&mut command);
    command.spawn().unwrap()
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(15));
    }
}

// Re-exec the test binary under the real image names. No real reclaude,
// credentials, provider, or external network is involved.
#[test]
fn reclaude_process_fixture() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let label = std::env::var(LABEL).unwrap();
    let dir = std::env::current_dir().unwrap();
    thread::spawn(|| {
        // Also clean up on a parent assertion failure.
        thread::sleep(Duration::from_secs(40));
        std::process::exit(2);
    });
    match role.as_str() {
        "launcher" => {
            let mut daemon = (label == "a").then(|| spawn(&dir, "reclaude.exe", "daemon", ""));
            let mut cli = spawn(&dir, "claude.exe", "cli", &label);
            fs::write(dir.join(format!("{label}.pid")), cli.id().to_string()).unwrap();
            let _ = cli.wait().unwrap();
            if let Some(child) = &mut daemon {
                let _ = child.wait();
            }
        }
        "daemon" => {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            fs::write(dir.join("daemon.pid"), std::process::id().to_string()).unwrap();
            fs::write(
                dir.join("address"),
                listener.local_addr().unwrap().to_string(),
            )
            .unwrap();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                thread::spawn(move || {
                    let mut byte = [0];
                    while stream.read_exact(&mut byte).is_ok() {
                        if stream.write_all(&byte).is_err() {
                            break;
                        }
                    }
                });
                if dir.join("done").exists() {
                    break;
                }
            }
        }
        "helper" => thread::sleep(Duration::from_secs(30)),
        "cli" => {
            // This helper belongs to A and must go away even though the
            // proxy sibling stays alive.
            let mut helper = (label == "a").then(|| spawn(&dir, "claude.exe", "helper", &label));
            if let Some(child) = &helper {
                fs::write(dir.join("helper.pid"), child.id().to_string()).unwrap();
            }
            wait_for("daemon address", || {
                fs::read_to_string(dir.join("address")).is_ok_and(|s| !s.is_empty())
            });
            let mut stream =
                TcpStream::connect(fs::read_to_string(dir.join("address")).unwrap()).unwrap();
            for turn in 1..=2 {
                wait_for("prompt", || {
                    dir.join(format!("{label}.{turn}.send")).exists()
                });
                stream.write_all(&[turn]).unwrap();
                let mut reply = [0];
                stream.read_exact(&mut reply).unwrap();
                fs::write(dir.join(format!("{label}.{turn}.reply")), reply).unwrap();
            }
            if let Some(child) = &mut helper {
                let _ = child.wait();
            }
        }
        _ => panic!("unexpected fixture role"),
    }
}

fn send_and_receive(dir: &Path, label: &str, turn: u8) {
    fs::write(dir.join(format!("{label}.{turn}.send")), []).unwrap();
    wait_for(&format!("{label} response {turn}"), || {
        fs::read(dir.join(format!("{label}.{turn}.reply"))).is_ok_and(|bytes| bytes == [turn])
    });
}

#[test]
fn stopping_a_reclaude_session_preserves_other_clients_and_the_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let exe = std::env::current_exe().unwrap();
    for name in ["reclaude.exe", "claude.exe"] {
        let target = dir.join(name);
        if fs::hard_link(&exe, &target).is_err() {
            fs::copy(&exe, target).unwrap();
        }
    }
    let mut a = spawn(dir, "reclaude.exe", "launcher", "a");
    let _a = process::owned_by(-39001, || process::track(a.id()));
    send_and_receive(dir, "a", 1);
    let daemon_pid = fs::read_to_string(dir.join("daemon.pid"))
        .unwrap()
        .parse()
        .unwrap();
    let daemon = super::Target::open(daemon_pid).unwrap();
    let a_cli = fs::read_to_string(dir.join("a.pid"))
        .unwrap()
        .parse()
        .unwrap();
    let a_cli = super::Target::open(a_cli).unwrap();
    let helper_pid = fs::read_to_string(dir.join("helper.pid"))
        .unwrap()
        .parse()
        .unwrap();
    let helper = super::Target::open(helper_pid).unwrap();
    let mut b = spawn(dir, "reclaude.exe", "launcher", "b");
    let _b = process::owned_by(-39002, || process::track(b.id()));
    send_and_receive(dir, "b", 1);

    crate::provider::retire_session(-39001);
    wait_for("stopped launcher", || a.try_wait().unwrap().is_some());
    wait_for("stopped Claude CLI", || {
        super::times(&a_cli.handle).is_some_and(|(_, exit)| exit != 0)
    });
    wait_for("stopped session helper", || {
        super::times(&helper.handle).is_some_and(|(_, exit)| exit != 0)
    });
    // Also exercise Wire::drop's second termination when the launcher has already exited.
    process::terminate(&mut a);
    send_and_receive(dir, "b", 2);
    let mut next = spawn(dir, "reclaude.exe", "launcher", "replacement");
    let _next = process::owned_by(-39001, || process::track(next.id()));
    send_and_receive(dir, "replacement", 1);
    send_and_receive(dir, "replacement", 2);
    assert!(next.wait().unwrap().success());
    assert!(b.wait().unwrap().success());
    fs::write(dir.join("done"), []).unwrap();
    TcpStream::connect(fs::read_to_string(dir.join("address")).unwrap()).unwrap();
    wait_for("fixture daemon to exit", || {
        super::times(&daemon.handle).is_some_and(|(_, exited)| exited != 0)
    });
}
