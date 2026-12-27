//! The command line: the web server, and the jobs that it runs beside itself.

use seven_wonders::accounts;
use seven_wonders::arena;
use seven_wonders::lobby::board_pools;
use seven_wonders::review::{study, CHECKED};
use seven_wonders::rng::Rng;
use seven_wonders::room::Room;
use seven_wonders::rooms::{Config, Server};
use seven_wonders::server::{build_id, Site};
use seven_wonders::system;
use std::error::Error;
use std::net::{Ipv4Addr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

const HELP: &str = "\
Serve the game. Without options only this computer can open it.

  seven-wonders [--lan] [--tailscale] [--port N] [--open] [--attached] [--data FOLDER]

  --lan           let everyone on this network open it
  --tailscale     let your Tailscale network open it, over HTTPS
  --port N        use another port
  --open          open it in the browser
  --attached      stop when the program that started this one stops
  --data FOLDER   the folder for accounts and saves

Look after the accounts of a server:

  seven-wonders accounts list [--data FOLDER]
  seven-wonders accounts admin NAME [--data FOLDER]       make someone an admin
  seven-wonders accounts password NAME [--data FOLDER]    give someone a new password

Play the next games of the networks that people sent:

  seven-wonders arena FOLDER
";

type Done = Result<(), Box<dyn Error>>;

fn main() {
    if let Err(problem) = run(std::env::args().skip(1).collect()) {
        eprintln!("{problem}");
        std::process::exit(1);
    }
}

fn run(mut args: Vec<String>) -> Done {
    match args.first().map(String::as_str) {
        Some("arena") if args.len() == 2 => {
            let played = arena::play_batch(Path::new(&args[1]), arena::BATCH, Rng::secret());
            println!("{{\"played\": {}}}", played?);
            Ok(())
        }
        Some("review") if args.len() == 2 => review(Path::new(&args[1])),
        Some("build") if args.len() == 1 => {
            println!("{}", build_id(&root()?.join("web"), &std::env::current_exe()?)?);
            Ok(())
        }
        Some("accounts") => {
            args.remove(0);
            look_after_accounts(args)
        }
        _ => serve(args),
    }
}

/// The folder with `web`: the current one, or one that holds this program.
fn root() -> Result<PathBuf, Box<dyn Error>> {
    let (here, program) = (std::env::current_dir()?, system::full(&std::env::current_exe()?)?);
    let mut folders = [here.as_path()].into_iter().chain(program.ancestors().skip(1));
    let found = folders.find(|folder| folder.join("web/index.html").is_file());
    Ok(found
        .ok_or("There is no folder web with the site. Start this program from the folder that has it.")?
        .into())
}

/// Take `--name VALUE` out of the arguments.
fn option(args: &mut Vec<String>, name: &str) -> Result<Option<String>, String> {
    let Some(at) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if at + 1 == args.len() {
        return Err(format!("{name} needs a value."));
    }
    args.remove(at);
    Ok(Some(args.remove(at)))
}

fn flag(args: &mut Vec<String>, name: &str) -> bool {
    let before = args.len();
    args.retain(|a| a != name);
    args.len() < before
}

/// Work out what the choices of a seat cost. The game and the seat come in, and the file gets what is known so far.
fn review(path: &Path) -> Done {
    let (room, seat): (Room, usize) = serde_json::from_reader(std::io::stdin())?;
    let draft = path.with_extension("json.part");
    let mut failed = Ok(());
    study(&room, seat, CHECKED, |found| {
        let saved = std::fs::write(&draft, found.to_string()).and_then(|()| std::fs::rename(&draft, path));
        failed = std::mem::replace(&mut failed, Ok(())).and(saved);
    })?;
    Ok(failed?)
}

fn look_after_accounts(mut args: Vec<String>) -> Done {
    let data = match option(&mut args, "--data")? {
        Some(folder) => PathBuf::from(folder),
        None => root()?.join("data/family"),
    };
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if !matches!(words[..], ["list"] | ["admin" | "password", _]) {
        return Err(HELP.into());
    }
    if !data.join("accounts.sqlite").is_file() {
        return Err(format!("No accounts in {}. Choose the folder with --data.", data.display()).into());
    }
    let done = accounts::with(&data, |db| match words[..] {
        ["admin", name] => Ok(format!("{} is an admin.", db.make_admin(name)?)),
        ["password", name] => {
            let (name, password) = db.new_password(name)?;
            Ok(format!(
                "The new password of {name} is {password}. They can change it under Profile."
            ))
        }
        _ => {
            let line = |(id, name, admin): &(i64, String, bool)| {
                format!("{id} {name}{}", if *admin { " (admin)" } else { "" })
            };
            Ok(db.everyone()?.iter().map(line).collect::<Vec<_>>().join("\n"))
        }
    });
    println!("{}", done?);
    Ok(())
}

fn serve(mut args: Vec<String>) -> Done {
    if flag(&mut args, "--help") || flag(&mut args, "-h") {
        print!("{HELP}");
        return Ok(());
    }
    let (lan, tailscale, open, attached) = (
        flag(&mut args, "--lan"),
        flag(&mut args, "--tailscale"),
        flag(&mut args, "--open"),
        flag(&mut args, "--attached"),
    );
    let (port, data) = (option(&mut args, "--port")?, option(&mut args, "--data")?);
    if let Some(unknown) = args.first() {
        return Err(format!("Unknown option {unknown}.\n\n{HELP}").into());
    }
    let shared = lan || tailscale;
    let port = port.map_or(Ok(if shared { 4174 } else { 4173 }), |port| port.parse())?;
    let root = root()?;
    let data = data.map_or_else(|| root.join(if shared { "data/family" } else { "data" }), PathBuf::from);
    system::make_folder(&data)?;
    let setting = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let expert_bot = std::env::var("EXPERT_BOT").unwrap_or("everyone".into());
    let (web, program) = (root.join("web"), std::env::current_exe()?);
    let rooms = Arc::new(Server::new(Config {
        data: system::full(&data)?,
        coach: setting("COACH").unwrap_or(expert_bot.clone()),
        expert_bot,
        owner: setting("OWNER").unwrap_or_default().trim().into(),
        build: build_id(&web, &program)?,
        program,
    }));
    board_pools(); // takes a moment, so do it before the first visitor
    let listener = TcpListener::bind((
        if lan {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        },
        port,
    ))?;
    let port = listener.local_addr()?.port();
    println!("Open http://127.0.0.1:{port}/ on this computer.");
    if tailscale {
        println!("On your Tailscale network: {}", share_on_tailscale(port)?);
    }
    let mut address = Ipv4Addr::LOCALHOST.to_string();
    if lan {
        if let Some(own) = own_address() {
            println!("Same Wi-Fi: http://{own}:{port}/");
            address = own;
        }
        println!("Use a trusted home network. Press Control-C to stop.");
    }
    if open {
        system::open(&format!("http://{address}:{port}/"))?;
    }
    if attached {
        // The other side of the input closes with that program, also when it crashes.
        std::thread::spawn(|| {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            std::process::exit(0);
        });
    }
    rooms.start_work();
    Arc::new(Site::new(rooms, web, port)).serve(listener);
    Ok(())
}

/// The address of this computer on its network. Choosing a way to another address sends nothing.
fn own_address() -> Option<String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(("192.0.2.1", 9)).ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

/// Give the devices on the owner's Tailscale network an HTTPS address for this server, until it stops.
fn share_on_tailscale(port: u16) -> Result<String, Box<dyn Error>> {
    // Its Mac app keeps the program out of the usual places.
    let inside_app = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
    let program = if Path::new(inside_app).exists() {
        inside_app
    } else {
        "tailscale"
    };
    let ask = |args: &[&str]| -> Result<serde_json::Value, Box<dyn Error>> {
        let done = Command::new(program).args(args).output()?;
        if !done.status.success() {
            return Err(String::from_utf8_lossy(&done.stderr).trim().into());
        }
        Ok(serde_json::from_slice(&done.stdout).unwrap_or_default())
    };
    let failed = |e| format!("Tailscale could not share the game. Is it installed and connected?\n{e}");
    let status = ask(&["status", "--json"]).map_err(failed)?;
    let sharing = ask(&["serve", "status", "--json"]).map_err(failed)?;
    if sharing.as_object().is_some_and(|all| !all.is_empty()) {
        return Err(
            "Tailscale already shares something on this computer. Look at it with: tailscale serve status".into(),
        );
    }
    let name = status["Self"]["DNSName"]
        .as_str()
        .ok_or("Tailscale has no name for this computer.")?;
    // In the foreground it stops together with this program.
    Command::new(program)
        .args(["serve", &port.to_string()])
        .stdout(Stdio::null())
        .spawn()?;
    Ok(format!("https://{}/", name.trim_end_matches('.')))
}
