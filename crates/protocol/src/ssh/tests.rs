// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;

use super::*;

const ONE: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
const OTHER: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIB8eHRwbGhkYFxYVFBMSERAPDg0MCwoJCAcGBQQDAgEA";

/// Has a program in the place of `ssh`, which notes what it was started with.
struct Trial {
    folder: Scratch,
    ssh: Ssh,
}

impl Trial {
    /// `connects` is what it does besides telling its settings, as lines of `sh`. `$there` is what was
    /// to run on the other machine, and `$mark` the mark in it.
    fn new(connects: &str) -> Self {
        let folder = Scratch::new().unwrap();
        let (program, theirs) = (folder.0.join("ssh"), folder.0.join("their keys"));
        let text = format!(
            "#!/bin/sh\nfolder='{}'\nprintf '%s\\n' \"$@\" > \"$folder/asked\"\n\
             case \" $* \" in *' -G '*)\n\
             printf 'hostname mac.example\\nport 22\\nuserknownhostsfile %s /gone\\n' '{}'\n\
             echo 'globalknownhostsfile none'; exit;; esac\n\
             for there in \"$@\"; do :; done\n\
             mark=${{there##*echo \\\"}}; mark=${{mark%% *}}\n{connects}\n",
            folder.0.display(),
            theirs.display(),
        );
        fs::write(&program, text).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let ssh = Ssh {
            program,
            keys: KnownHosts::of(folder.0.join("own")),
            patience: Duration::from_secs(30),
            login: Login::of_app,
        };
        Self { folder, ssh }
    }

    fn connect(&self) -> Result<Connected> {
        self.ssh
            .connect(&destination(), Wish::Join, &Stop::default())
            .result
    }

    fn fails(&self) -> Failure {
        self.connect().unwrap_err()
    }

    fn uses_own_keys(&self) -> bool {
        let _ = self.connect();
        let asked = fs::read_to_string(self.folder.0.join("asked")).unwrap();
        let own = self.folder.0.join("own/known_hosts");
        let own = own.canonicalize().unwrap_or(own);
        asked.contains(&format!("UserKnownHostsFile=\"{}\"", own.display()))
    }
}

fn destination() -> Destination {
    Destination::new("mac").unwrap()
}

fn key() -> HostKey {
    HostKey::read(&format!("mac.example ssh-ed25519 {ONE}"), "mac.example").unwrap()
}

#[test]
fn a_destination_is_one_word_and_no_option() {
    for text in ["mac-mini", "me@192.0.2.10", "ssh://a@b:22", "::1"] {
        assert_eq!(Destination::new(text).unwrap().as_str(), text);
    }
    for text in [
        "",
        "-oProxyCommand=x",
        "a b",
        "a\nb",
        "a\u{0}",
        "a\u{3000}b",
    ] {
        assert_eq!(Destination::new(text), None, "{text:?}");
    }
}

#[test]
fn what_comes_after_the_line_is_the_connection() {
    let trial = Trial::new(
        "echo hello; echo \"$mark\"; echo \"x$mark {}\"\n\
         printf '%s {\"state\":\"ready\",\"version\":\"1.2.3\"}\\n\\000first' \"$mark\"; exec cat",
    );
    let connected = trial.connect().unwrap();
    assert_eq!(connected.opened.version.as_deref(), Some("1.2.3"));
    let mut stream = &connected.stream;
    let mut first = [0; 6];
    stream.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"\0first");
    stream.write_all(b"and back").unwrap();
    let mut back = [0; 8];
    stream.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"and back");
}

#[test]
fn the_end_of_either_side_is_the_end_of_both() {
    let ready = "printf '%s {\"state\":\"ready\"}\\n' \"$mark\"";
    let connected = Trial::new(ready).connect().unwrap();
    assert_eq!((&connected.stream).read(&mut [0]).unwrap(), 0);

    let trial = Trial::new(&format!("{ready}; sleep 60 & echo $!; wait"));
    let connected = trial.connect().unwrap();
    let mut pid = String::new();
    read_until(&connected.stream, Instant::now() + PATIENCE, |byte| {
        pid.push(char::from(byte));
        byte != b'\n'
    })
    .unwrap();
    let pid = pid.trim().parse().unwrap();
    assert!(redshift_os::group::exists(pid));
    drop(connected);
    let start = Instant::now();
    while redshift_os::group::exists(pid) {
        assert!(start.elapsed() < Duration::from_secs(10), "it goes on");
        sleep(POLL);
    }
}

#[test]
fn whoever_gives_up_does_not_wait() {
    // What `ssh` started is ended, too.
    let trial = Trial::new("sleep 60 & echo $! > \"$folder/pid\"; wait");
    let (stop, pid) = (Stop::default(), trial.folder.0.join("pid"));
    let stops = stop.clone();
    let other = std::thread::spawn(move || {
        let start = Instant::now();
        loop {
            let text = fs::read_to_string(&pid).unwrap_or_default();
            if text.ends_with('\n') {
                stops.stop();
                return (Instant::now(), text.trim().parse().unwrap());
            }
            assert!(start.elapsed() < PATIENCE, "it does not start");
            sleep(POLL);
        }
    });
    let tried = trial.ssh.connect(&destination(), Wish::Join, &stop);
    let ended = Instant::now();
    assert!(matches!(tried.result, Err(Failure::Stopped)));
    assert_eq!(tried.name.as_deref(), Some("mac.example"));
    let (stopped, pid) = other.join().unwrap();
    assert!(ended.duration_since(stopped) < Duration::from_secs(5));
    while redshift_os::group::exists(pid) {
        assert!(ended.elapsed() < Duration::from_secs(10), "it goes on");
        sleep(POLL);
    }
    // Nothing is started any more.
    fs::remove_file(trial.folder.0.join("asked")).unwrap();
    let again = trial.ssh.connect(&destination(), Wish::Join, &stop).result;
    assert!(matches!(again, Err(Failure::Stopped)));
    let looked = trial.ssh.look(&destination(), &stop);
    assert!(matches!(looked, Err(Failure::Stopped)));
    assert!(!trial.folder.0.join("asked").exists());
}

#[test]
fn a_connection_can_be_ended_from_another_thread() {
    let ready = "printf '%s {\"state\":\"ready\"}\\n' \"$mark\"; exec sleep 60";
    let (trial, stop) = (Trial::new(ready), Stop::default());
    let connected = trial
        .ssh
        .connect(&destination(), Wish::Join, &stop)
        .result
        .unwrap();
    stop.stop();
    assert_eq!((&connected.stream).read(&mut [0]).unwrap(), 0);
}

#[test]
fn each_way_to_fail_is_told_from_the_others() {
    let told =
        Trial::new("echo \"$mark {\\\"state\\\":\\\"off\\\",\\\"version\\\":\\\"1\\\"}\"").fails();
    assert!(matches!(
        told,
        Failure::Told(Opened {
            state: Standing::Off,
            ..
        })
    ));
    let missing = Trial::new("echo \"$mark missing\"").fails();
    assert!(matches!(missing, Failure::NoRedshift));
    // It got in there, so its words are not those of `ssh`.
    let old = Trial::new("echo 'Permission denied (' >&2; exit 1").fails();
    assert!(matches!(old, Failure::NoLine));
    let odd = Trial::new("echo \"$mark what\"").fails();
    assert!(matches!(odd, Failure::NoLine));
    let loud = Trial::new("exec yes").fails();
    assert!(matches!(loud, Failure::NoLine));
    let refused = Trial::new("echo 'x: Connection refused' >&2; exit 255").fails();
    assert!(matches!(refused, Failure::Refused(Refusal::NotListening)));
    let mut silent = Trial::new("exec sleep 60");
    silent.ssh.patience = Duration::from_secs(2);
    assert!(matches!(silent.fails(), Failure::Late));
    let mut gone = Trial::new("");
    gone.ssh.program = "/gone/ssh".into();
    assert!(matches!(gone.fails(), Failure::Io(_)));
}

#[test]
fn the_words_of_ssh_are_understood() {
    for (words, expected) in [
        (
            "No ED25519 host key is known for mac and you have requested strict checking.\r\n\
             Host key verification failed.",
            Refusal::UnknownKey,
        ),
        (
            "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\r\n\
             Host key verification failed.",
            Refusal::ChangedKey,
        ),
        (
            "@       WARNING: REVOKED HOST KEY DETECTED!               @",
            Refusal::RevokedKey,
        ),
        (
            "ssh: Could not resolve hostname mac: nodename nor servname provided, or not known",
            Refusal::NoSuchName,
        ),
        (
            "ssh: connect to host mac port 22: Connection refused",
            Refusal::NotListening,
        ),
        (
            "ssh: connect to host mac port 22: Operation timed out",
            Refusal::NoAnswer,
        ),
        (
            "a@mac: Permission denied (publickey,password).",
            Refusal::NotLetIn,
        ),
    ] {
        assert!(
            matches!(why(words), Failure::Refused(found) if found == expected),
            "{words}"
        );
    }
    let other = why("first\nkex: \u{1b}[1mbroken\r\n\n");
    assert!(matches!(other, Failure::Other(line) if line == "kex: [1mbroken"));
}

#[test]
fn a_machine_is_looked_for_in_the_users_files_first() {
    let trial = Trial::new("exit 255");
    assert!(!trial.uses_own_keys(), "nobody knows it");
    trial.ssh.keys.add(&key()).unwrap();
    assert!(trial.uses_own_keys());
    let theirs = trial.folder.0.join("their keys");
    fs::write(&theirs, format!("other.example ssh-ed25519 {ONE}\n")).unwrap();
    assert!(trial.uses_own_keys());
    fs::write(&theirs, format!("@revoked mac.example ssh-ed25519 {ONE}\n")).unwrap();
    assert!(!trial.uses_own_keys(), "the user has the last word");
    fs::set_permissions(&theirs, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(matches!(trial.fails(), Failure::Keys(Trouble::Io(_))));
    fs::remove_file(&theirs).unwrap();
    let own = trial.ssh.keys.path().unwrap();
    fs::set_permissions(own, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(trial.fails(), Failure::Keys(Trouble::Unsafe)));
}

#[test]
fn a_list_of_files_means_all_that_it_can() {
    let paths = |list: &str| -> Vec<String> {
        let all = files(list);
        all.iter().map(|path| path.display().to_string()).collect()
    };
    assert_eq!(paths("/a b/c /d"), ["/a", "/a b/c", "/a b/c /d", "/d"]);
    assert!(paths("none").is_empty() && paths("").is_empty());
}

#[test]
fn a_key_is_taken_from_a_file_that_is_gone_then() {
    let line = key().to_string();
    let scan = |writes: &str| {
        Trial::new(&format!(
            "for it in \"$@\"; do case \"$it\" in UserKnownHostsFile=*) \
             f=${{it#*=\\\"}}; f=${{f%\\\"}};; esac; done\n\
             echo \"$f\" > \"$folder/file\"\n{writes}\necho 'x: Permission denied (x).' >&2; exit 255"
        ))
    };
    let trial = scan(&format!("echo '{line}' > \"$f\""));
    assert_eq!(
        trial.ssh.look(&destination(), &Stop::default()).unwrap(),
        key()
    );
    let file = fs::read_to_string(trial.folder.0.join("file")).unwrap();
    assert!(!Path::new(file.trim()).parent().unwrap().exists());
    assert!(
        trial.ssh.keys.key_of("mac.example").unwrap().is_none(),
        "nobody agreed"
    );

    let examine = || trial.ssh.examine(&destination(), &Stop::default()).unwrap();
    assert!(matches!(examine(), Examined::Own { before: None, key: now } if now == key()));
    let old = HostKey::read(&format!("mac.example ssh-ed25519 {OTHER}"), "mac.example").unwrap();
    trial.ssh.keys.add(&old).unwrap();
    assert!(matches!(
        examine(),
        Examined::Own { before: Some(before), key: now } if before == old && now == key()
    ));
    // It is not even connected to.
    fs::write(trial.folder.0.join("their keys"), format!("{old}\n")).unwrap();
    fs::remove_file(trial.folder.0.join("file")).unwrap();
    assert!(matches!(examine(), Examined::Users { clears: None }));
    assert!(!trial.folder.0.join("file").exists());

    let another = scan(&format!("echo '{}' > \"$f\"", line.replace("mac.", "pc.")));
    let looked = another.ssh.look(&destination(), &Stop::default());
    assert!(matches!(looked, Err(Failure::Other(_))));
    let none = scan("").ssh.look(&destination(), &Stop::default());
    assert!(matches!(none, Err(Failure::Refused(Refusal::NotLetIn))));
}

#[test]
fn a_path_reaches_ssh_as_it_is() {
    let [_, option, ..] = own_keys(Path::new("/a b/50%/keys")).unwrap();
    assert_eq!(option, "UserKnownHostsFile=\"/a b/50%%/keys\"");
    for path in ["/a\"b", "/a\\b", "/${HOME}/a", "/a\nb"] {
        assert!(own_keys(Path::new(path)).is_err(), "{path}");
    }
}

/// The real one, which connects to nothing here.
#[test]
fn the_settings_of_the_user_change_only_what_they_may() {
    let folder = Scratch::new().unwrap();
    let (config, keys) = (folder.0.join("config"), folder.0.join("my keys"));
    let text = format!(
        "Hostname MAC.example\nPort 2222\nUserKnownHostsFile \"{}\" /other\nGlobalKnownHostsFile none\n\
         ForkAfterAuthentication yes\nStdinNull yes\nSessionType none\nRequestTTY force\n\
         Tunnel yes\nPermitLocalCommand yes\nRemoteCommand date\nForwardAgent yes\n\
         ControlMaster auto\nControlPath /tmp/x\nStrictHostKeyChecking no\nLogLevel QUIET\n\
         BatchMode no\nHashKnownHosts yes\nUpdateHostKeys yes\nVerifyHostKeyDNS yes\n\
         CheckHostIP yes\nForwardX11 yes\nCompression no\nConnectTimeout 1\n\
         ServerAliveInterval 1\nServerAliveCountMax 1\nClearAllForwardings no\nEscapeChar a\n",
        keys.display()
    );
    fs::write(&config, text).unwrap();
    let output = Command::new(SSH)
        .arg("-F")
        .arg(&config)
        .arg("-T")
        .args(options())
        .args(["-G", "--", "mac", "true"])
        .output()
        .unwrap();
    let told = String::from_utf8(output.stdout).unwrap();
    let settings = Settings::read(&told).unwrap();
    assert_eq!(settings.name, "[mac.example]:2222");
    assert!(settings.files.contains(&keys), "{told}");
    for line in [
        "batchmode yes",
        "connecttimeout 15",
        "serveraliveinterval 15",
        "serveralivecountmax 3",
        "stricthostkeychecking true",
        "updatehostkeys false",
        "checkhostip no",
        "verifyhostkeydns false",
        "controlmaster false",
        "clearallforwardings yes",
        "forwardagent no",
        "forwardx11 no",
        "tunnel false",
        "permitlocalcommand no",
        "sessiontype default",
        "forkafterauthentication no",
        "stdinnull no",
        "compression yes",
        "loglevel ERROR",
        "hashknownhosts no",
        "escapechar none",
        "requesttty false",
    ] {
        assert!(told.lines().any(|told| told == line), "{line}\n{told}");
    }
    for name in ["controlpath ", "remotecommand "] {
        let is_off = |line: &str| !line.starts_with(name) || line.ends_with(" none");
        assert!(told.lines().all(is_off), "{name}\n{told}");
    }
}

#[test]
fn redshift_is_found_by_any_shell_where_apps_are() {
    let folder = Scratch::new().unwrap();
    let (none, has) = (folder.0.join("none"), folder.0.join("has it"));
    let program = has.join("Redshift.app/Contents/MacOS/redshift");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::write(&program, "#!/bin/sh\necho \"runs $*\"\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |shell: &str, wish, folders: &str| {
        let output = Command::new(shell)
            .args(["-c", &line_there("a1", wish, folders)])
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let both = format!("\"{}\" \"{}\"", none.display(), has.display());
    for shell in ["/bin/sh", "/bin/bash", "/bin/zsh", "/bin/tcsh"] {
        assert_eq!(
            run(shell, Wish::Join, &both),
            "runs --connect a1\n",
            "{shell}"
        );
        let starts = run(shell, Wish::Start, &both);
        assert_eq!(starts, "runs --connect a1 start\n", "{shell}");
        let missing = run(shell, Wish::Start, &format!("\"{}\"", none.display()));
        assert_eq!(missing, "a1 missing\n", "{shell}");
    }
}
