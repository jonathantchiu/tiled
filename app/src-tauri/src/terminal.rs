//! Terminals for the person. The model has no way to reach them.
use std::{
    collections::HashMap,
    ffi::OsString,
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// Output the page has not drawn yet may grow to this before the program has to wait.
const MOST_UNDRAWN: usize = 1 << 20;

struct Terminal {
    screen: File,
    pid: i32,
    ended: AtomicBool,
    /// Nobody looks any more. A program cannot end before all its output is read.
    closing: AtomicBool,
    undrawn: Mutex<usize>,
    drawn: Condvar,
}

#[derive(Default)]
pub struct Terminals {
    all: Mutex<HashMap<u32, Arc<Terminal>>>,
    last: AtomicU32,
}

fn ok(result: i32) -> io::Result<()> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn size(columns: u16, rows: u16) -> libc::winsize {
    libc::winsize { ws_row: rows.max(1), ws_col: columns.max(1), ws_xpixel: 0, ws_ypixel: 0 }
}

/// The two ends of a new terminal: the screen, and what the shell talks to.
fn pair(columns: u16, rows: u16) -> io::Result<(File, File)> {
    let (mut screen, mut shell) = (0, 0);
    let mut size = size(columns, rows);
    // SAFETY: plain system calls. The two numbers are valid once openpty succeeds, and each gets one owner.
    unsafe {
        ok(libc::openpty(&mut screen, &mut shell, std::ptr::null_mut(), std::ptr::null_mut(), &mut size))?;
        let ends = (File::from(OwnedFd::from_raw_fd(screen)), File::from(OwnedFd::from_raw_fd(shell)));
        for fd in [screen, shell] {
            ok(libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC))?;
        }
        Ok(ends)
    }
}

/// Whether there is more to read within a moment.
fn more_soon(file: &File) -> bool {
    let mut wanted = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: plain system call on one valid entry.
    unsafe { libc::poll(&mut wanted, 1, 2) == 1 && wanted.revents & libc::POLLIN != 0 }
}

impl Terminal {
    /// The program that gets what is typed. The shell itself when it only waits.
    fn front(&self) -> i32 {
        // SAFETY: plain system call on a file this terminal owns.
        unsafe { libc::tcgetpgrp(self.screen.as_raw_fd()) }
    }
    fn signal(&self, signal: i32) {
        for group in [self.front(), self.pid] {
            if group > 1 {
                // SAFETY: plain system call; a group that no longer exists is only an error result.
                unsafe { libc::kill(-group, signal) };
            }
        }
    }
}

impl Terminals {
    /// Starts the person's shell in a folder. `out` gets everything it prints, and None when it has ended.
    pub fn open(&self, shell: OsString, dir: &Path, columns: u16, rows: u16, out: impl Fn(Option<Vec<u8>>) + Send + Sync + 'static) -> io::Result<u32> {
        let (screen, end) = pair(columns, rows)?;
        let name = Path::new(&shell).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut command = Command::new(&shell);
        command
            .arg0(format!("-{name}")) // a leading dash makes it a login shell, as in Terminal
            .current_dir(dir)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env_remove("TERM_PROGRAM")
            .stdin(Stdio::from(end.try_clone()?))
            .stdout(Stdio::from(end.try_clone()?))
            .stderr(Stdio::from(end));
        if std::env::var_os("LANG").is_none() {
            command.env("LANG", "en_US.UTF-8");
        }
        // SAFETY: between fork and exec only plain system calls run. They make the terminal the shell's own.
        unsafe {
            command.pre_exec(|| {
                // Whoever started the app may have ignored some of these, and programs would inherit that.
                for signal in [libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP, libc::SIGTTIN, libc::SIGTTOU, libc::SIGHUP, libc::SIGTERM, libc::SIGCHLD] {
                    libc::signal(signal, libc::SIG_DFL);
                }
                ok(libc::setsid())?;
                ok(libc::ioctl(0, libc::TIOCSCTTY as libc::c_ulong, 0))
            });
        }
        let mut child = command.spawn()?;
        drop(command); // it still holds the shell's end
        let mut reader = screen.try_clone()?;
        let terminal = Arc::new(Terminal { screen, pid: child.id() as i32, ended: false.into(), closing: false.into(), undrawn: Mutex::new(0), drawn: Condvar::new() });
        let id = self.last.fetch_add(1, SeqCst) + 1;
        self.all.lock().unwrap().insert(id, terminal.clone());

        let out = Arc::new(out);
        let (finished, is_finished) = mpsc::channel::<()>();
        let (print, from) = (out.clone(), terminal.clone());
        thread::spawn(move || {
            let _finished = finished; // dropped at the end, which the other thread notices
            let mut part = vec![0; 1 << 16];
            while let Ok(mut n @ 1..) = reader.read(&mut part) {
                // Programs print in small pieces. What follows at once goes along, because each message to the page costs time.
                while n < part.len() && more_soon(&reader) {
                    match reader.read(&mut part[n..]) {
                        Ok(m @ 1..) => n += m,
                        _ => break,
                    }
                }
                if from.closing.load(SeqCst) {
                    continue;
                }
                *from.undrawn.lock().unwrap() += n;
                print(Some(part[..n].to_vec()));
                let waiting = from.drawn.wait_while(from.undrawn.lock().unwrap(), |n| *n > MOST_UNDRAWN && !from.closing.load(SeqCst));
                drop(waiting);
            }
        });
        thread::spawn(move || {
            let _ = child.wait();
            // Something the shell left behind may hold the terminal open, so this does not wait for long.
            let _ = is_finished.recv_timeout(Duration::from_millis(500));
            terminal.ended.store(true, SeqCst);
            out(None);
        });
        Ok(id)
    }

    fn get(&self, id: u32) -> Option<Arc<Terminal>> {
        self.all.lock().unwrap().get(&id).filter(|t| !t.ended.load(SeqCst)).cloned()
    }

    pub fn write(&self, id: u32, text: &str) -> io::Result<()> {
        let Some(terminal) = self.get(id) else { return Ok(()) };
        (&terminal.screen).write_all(text.as_bytes())
    }

    /// The page has drawn this many bytes.
    pub fn drawn(&self, id: u32, bytes: usize) {
        if let Some(terminal) = self.get(id) {
            let mut undrawn = terminal.undrawn.lock().unwrap();
            *undrawn = undrawn.saturating_sub(bytes);
            terminal.drawn.notify_all();
        }
    }

    pub fn resize(&self, id: u32, columns: u16, rows: u16) {
        if let Some(terminal) = self.get(id) {
            // SAFETY: plain system call on a file this terminal owns.
            unsafe { libc::ioctl(terminal.screen.as_raw_fd(), libc::TIOCSWINSZ, &size(columns, rows)) };
        }
    }

    /// How many are running something right now.
    pub fn busy(&self) -> usize {
        self.all.lock().unwrap().values().filter(|t| !t.ended.load(SeqCst) && t.front() > 1 && t.front() != t.pid).count()
    }

    /// Ends every terminal and what runs in it.
    pub fn close_all(&self) {
        let all: Vec<_> = self.all.lock().unwrap().drain().map(|(_, t)| t).filter(|t| !t.ended.load(SeqCst)).collect();
        for t in &all {
            let undrawn = t.undrawn.lock().unwrap();
            t.closing.store(true, SeqCst);
            drop(undrawn);
            t.drawn.notify_all();
            t.signal(libc::SIGHUP);
        }
        let start = Instant::now();
        while all.iter().any(|t| !t.ended.load(SeqCst)) && start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(20));
        }
        all.iter().filter(|t| !t.ended.load(SeqCst)).for_each(|t| t.signal(libc::SIGKILL));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Screen {
        terminals: Terminals,
        id: u32,
        seen: Arc<Mutex<(String, bool)>>,
        _dir: tempfile::TempDir,
    }

    fn screen(ready: bool) -> Screen {
        let dir = tempfile::tempdir().unwrap();
        let seen = Arc::new(Mutex::new((String::new(), false)));
        let (terminals, to) = (Terminals::default(), seen.clone());
        let id = terminals
            .open("/bin/sh".into(), dir.path(), 91, 33, move |bytes| match bytes {
                Some(bytes) => to.lock().unwrap().0 += &String::from_utf8_lossy(&bytes),
                None => to.lock().unwrap().1 = true,
            })
            .unwrap();
        let s = Screen { terminals, id, seen, _dir: dir };
        if ready {
            s.run("PS1=; stty -echo; echo rea''dy");
            s.until("ready");
        }
        s
    }

    impl Screen {
        fn run(&self, line: &str) {
            self.terminals.write(self.id, &format!("{line}\r")).unwrap();
        }
        fn wait(&self, what: impl Fn(&(String, bool)) -> bool) {
            let start = Instant::now();
            while !what(&self.seen.lock().unwrap()) {
                assert!(start.elapsed() < Duration::from_secs(10), "{:?}", self.seen.lock().unwrap());
                thread::sleep(Duration::from_millis(10));
            }
        }
        fn until(&self, text: &str) {
            self.wait(|(seen, _)| seen.contains(text));
        }
    }

    #[test]
    fn it_is_a_real_terminal_in_the_folder() {
        let s = screen(true);
        s.run("tty; stty size; echo at-$(basename $PWD) $0 $TERM");
        s.until("/dev/tty");
        s.until("33 91");
        s.until(&format!("at-{} -sh xterm-256color", s._dir.path().file_name().unwrap().to_str().unwrap()));
        s.terminals.resize(s.id, 40, 20);
        s.run("stty size");
        s.until("20 40");
    }

    #[test]
    fn control_c_stops_a_program_but_not_the_shell() {
        let s = screen(true);
        assert_eq!(s.terminals.busy(), 0);
        s.run("sleep 60");
        let start = Instant::now();
        while s.terminals.busy() == 0 {
            assert!(start.elapsed() < Duration::from_secs(5));
        }
        // The shell first gives the terminal to the program, and only then is it ready for signals.
        thread::sleep(Duration::from_millis(300));
        s.terminals.write(s.id, "\x03").unwrap();
        while s.terminals.busy() > 0 {
            assert!(start.elapsed() < Duration::from_secs(5));
        }
        thread::sleep(Duration::from_millis(100));
        s.run("echo still-$((40+2))");
        s.until("still-42");
        assert_eq!(s.terminals.busy(), 0);
    }

    #[test]
    fn it_says_when_the_shell_has_ended() {
        let s = screen(true);
        s.run("sleep 30 & echo bye; exit");
        s.wait(|(seen, ended)| *ended && seen.contains("bye"));
        assert!(s.terminals.write(s.id, "x").is_ok());
        assert_eq!(s.terminals.busy(), 0);
    }

    #[test]
    fn a_flood_waits_for_the_page() {
        let s = screen(true);
        s.run("yes");
        thread::sleep(Duration::from_millis(700));
        let before = s.seen.lock().unwrap().0.len();
        assert!(before < 2 * MOST_UNDRAWN, "{before}");
        s.terminals.drawn(s.id, before);
        s.wait(|(seen, _)| seen.len() > before);
        s.terminals.close_all();
        s.wait(|(_, ended)| *ended);
    }

    #[test]
    fn closing_ends_what_runs_inside() {
        let s = screen(true);
        s.run("sleep 987 & echo pid=$!=; sleep 988");
        s.until("=\r\n");
        let text = s.seen.lock().unwrap().0.clone();
        let pid: i32 = text.split("pid=").nth(1).unwrap().split('=').next().unwrap().parse().unwrap();
        s.terminals.close_all();
        s.wait(|(_, ended)| *ended);
        thread::sleep(Duration::from_millis(100));
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the background program goes on");
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        assert!(Terminals::default().open("/bin/sh".into(), Path::new("/nowhere"), 80, 24, |_| ()).is_err());
    }
}
