//! `kite auth`: manage the account that guards the studio.
//!
//! The account itself -- how a password is hashed, where it is kept, what a
//! session is signed with -- is [`crate::auth`], because the server reads the
//! same file. What lives here is the three things a person does to it: look at
//! it, set it, and take it away.
//!
//! A password is never echoed. It is typed with the terminal's echoing turned
//! off, or piped, which is what a deploy script does -- a script that had to
//! fake a terminal to hand over a password is a script that put the password in
//! its history.

use std::io::{self, IsTerminal, Read};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use serde::Serialize;

use crate::auth::{self, Source};
use crate::project;

/// `kite auth`: manage the account that guards the studio.
#[derive(Debug, Args)]
pub struct Auth {
    #[command(subcommand)]
    cmd: AuthCmd,
}

#[derive(Debug, Subcommand)]
enum AuthCmd {
    /// Report whether the studio asks for a password
    Status,

    /// Create or change the studio account
    #[command(name = "set-password")]
    SetPassword(SetPassword),

    /// Delete the stored account, leaving the studio open
    Remove,
}

pub fn run(cmd: Auth, json: bool) -> ExitCode {
    match auth_cmd(cmd, json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Stop(reason)) => {
            eprintln!("kite: {reason}");
            ExitCode::FAILURE
        }
    }
}

struct Stop(String);

#[derive(Debug, Serialize)]
struct Report {
    configured: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    user: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    source: String,
}

fn auth_cmd(cmd: Auth, json: bool) -> Result<(), Stop> {
    match cmd.cmd {
        AuthCmd::Status => status(json),
        AuthCmd::SetPassword(cmd) => set_password(&cmd),
        AuthCmd::Remove => remove(),
    }
}

fn status(json: bool) -> Result<(), Stop> {
    let root = project::open_root().map_err(|err| Stop(format!("{err:#}")))?;

    // `open` reads the environment first, and an account named there is one
    // this command can report and not change: the file is what it manages.
    let account = auth::open(&root).map_err(|err| Stop(format!("{err:#}")))?;

    let report = match &account {
        Some(account) => Report {
            configured: true,
            user: account.user().to_owned(),
            source: match account.source() {
                Source::File => auth::FILE.to_owned(),
                // Go names the variable, not the file, because that is where
                // this account is and where a change would have to be made.
                Source::Environment => "KITE_ADMIN_PASSWORD".to_owned(),
            },
        },
        None => Report {
            configured: false,
            user: String::new(),
            source: String::new(),
        },
    };

    if json {
        return write_json(&report);
    }

    if !report.configured {
        println!("no account: the studio is open to anyone who can reach it\n");
        println!("run 'kite auth set-password' before serving on anything but localhost");
        return Ok(());
    }
    println!("user    {}", report.user);
    println!("from    {}", report.source);
    Ok(())
}

#[derive(Debug, Args)]
struct SetPassword {
    /// the name to sign in with (default admin)
    #[arg(long)]
    user: Option<String>,

    /// read the password from standard input instead of asking
    #[arg(long)]
    stdin: bool,
}

fn set_password(cmd: &SetPassword) -> Result<(), Stop> {
    let root = project::open_root().map_err(|err| Stop(format!("{err:#}")))?;

    // An existing account keeps its name unless one is given, so changing a
    // password cannot quietly rename the account.
    let user = match &cmd.user {
        Some(user) => user.clone(),
        None => match auth::load(&root) {
            Ok(Some(existing)) => existing.user().to_owned(),
            _ => "admin".to_owned(),
        },
    };

    let password = read_password(cmd.stdin)?;
    auth::set_password(&root, &user, &password).map_err(|err| Stop(err.message().to_owned()))?;

    println!("account {user} written to {}", auth::FILE);
    // A password in the environment wins over the stored one, so an account
    // written here while one is also set there is an account that will not be
    // the one a sign-in is checked against.
    if auth::from_env().ok().flatten().is_some() {
        println!("\nnote: KITE_ADMIN_PASSWORD is set here and takes precedence");
        println!("      over the stored account while it is");
    }
    Ok(())
}

fn remove() -> Result<(), Stop> {
    let root = project::open_root().map_err(|err| Stop(format!("{err:#}")))?;

    // A removal of something that is not there is refused rather than accepted:
    // a script that ran `kite auth remove` twice should be told the second
    // time that there was nothing to take away. `auth::remove` is idempotent on
    // purpose -- the server calls it where a missing file is the state asked
    // for -- so the check is here, in the door that has a person behind it.
    if root.join(auth::FILE).exists() {
        auth::remove(&root).map_err(|err| Stop(err.message().to_owned()))?;
        println!("account removed; the studio is open again");
        println!("a server on anything but localhost will now refuse to start");
        return Ok(());
    }
    Err(Stop("there is no stored account to remove".to_owned()))
}

/// Asks for a password twice without echoing it, or reads what was piped.
///
/// A piped password is read as it is: a deployment script has no terminal to
/// type into, and asking it to fake one is how passwords end up in shell
/// history instead.
fn read_password(stdin: bool) -> Result<String, Stop> {
    if stdin || !io::stdin().is_terminal() {
        let mut data = String::new();
        io::stdin()
            .read_to_string(&mut data)
            .map_err(|err| Stop(format!("could not read the password: {err}")))?;
        return Ok(data.trim_end_matches(['\r', '\n']).to_owned());
    }

    let first = ask("new password: ")?;
    let second = ask("again: ")?;
    if first != second {
        return Err(Stop("the two passwords do not match".to_owned()));
    }
    Ok(first)
}

/// Asks once, with the terminal's echo off while the answer is typed.
fn ask(prompt: &str) -> Result<String, Stop> {
    use std::io::Write;

    print!("{prompt}");
    io::stdout()
        .flush()
        .map_err(|err| Stop(format!("could not write the prompt: {err}")))?;

    let typed =
        echo_off_read().map_err(|err| Stop(format!("could not read the password: {err}")))?;
    // The password never reached the terminal, so it cannot be left on screen
    // or scrolled back to; the newline after it is the command's own.
    println!();
    Ok(typed)
}

/// Reads one line with echoing turned off, on the console this binary is
/// attached to.
///
/// The console is asked directly rather than the standard streams: a shell that
/// redirected one of them is not a shell a password is being typed into.
///
/// Public because `kite github connect` asks for a token the same way, and a
/// second copy of the console handling is a second copy of the bug it is for.
#[cfg(windows)]
pub fn echo_off_read() -> io::Result<String> {
    use std::os::raw::c_int;
    use std::os::windows::io::AsRawHandle;

    // https://learn.microsoft.com/en-us/windows/console/setconsolemode
    // `ENABLE_ECHO_INPUT` is 0x0004.
    const ENABLE_ECHO_INPUT: c_int = 0x0004;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleMode(handle: *mut i32, mode: *mut c_int) -> c_int;
        fn SetConsoleMode(handle: *mut i32, mode: c_int) -> c_int;
        fn ReadConsoleW(
            handle: *mut i32,
            buffer: *mut u16,
            length: u32,
            read: *mut u32,
            control: *mut u8,
        ) -> c_int;
    }

    let stdin = io::stdin();
    let handle = stdin.as_raw_handle() as *mut i32;
    if handle.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no console to ask for a password on",
        ));
    }

    let mut mode: c_int = 0;
    if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
        return Err(io::Error::last_os_error());
    }

    let hidden = mode & !ENABLE_ECHO_INPUT;
    // Echo goes back on when this is dropped, including on an early return or
    // a panic, so a failed read does not leave a terminal nobody can see in.
    let restored = Hidden {
        handle,
        mode,
        armed: true,
    };
    if unsafe { SetConsoleMode(handle, hidden) } == 0 {
        drop(restored);
        return Err(io::Error::last_os_error());
    }

    let mut buffer = vec![0u16; 4096];
    let mut read = 0u32;
    let ok = unsafe {
        ReadConsoleW(
            handle,
            buffer.as_mut_ptr(),
            4096,
            &mut read,
            std::ptr::null_mut(),
        )
    };
    drop(restored);
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    let text: Vec<u16> = buffer[..read as usize]
        .iter()
        .copied()
        .take_while(|&c| c != b'\r' as u16 && c != b'\n' as u16)
        .collect();
    String::from_utf16(&text)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the password is not text"))
}

/// Puts the console's echo back when it is dropped, including on a panic.
#[cfg(windows)]
struct Hidden {
    handle: *mut i32,
    mode: i32,
    armed: bool,
}

#[cfg(windows)]
impl Drop for Hidden {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        use std::os::raw::c_int;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetConsoleMode(handle: *mut i32, mode: c_int) -> c_int;
        }
        unsafe {
            SetConsoleMode(self.handle, self.mode);
        }
    }
}

/// A terminal that is not the Windows console: reading a line is all there is
/// to do, and a terminal on these platforms hides the password itself when the
/// program has asked it to.
#[cfg(not(windows))]
pub fn echo_off_read() -> io::Result<String> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

fn write_json<T: Serialize>(value: &T) -> Result<(), Stop> {
    crate::indexcmd::write_json(value).map_err(|err| Stop(format!("{err:#}")))
}
