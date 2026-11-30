use clap::{Arg, Command};
use clap_complete::{Shell, generate};
pub fn emit(shell: &str) -> Result<(), String> {
    let target = match shell {
        "bash" => Shell::Bash,
        "zsh" => Shell::Zsh,
        "fish" => Shell::Fish,
        _ => return Err("expected bash, zsh or fish".into()),
    };
    let seconds = || Arg::new("seconds").long("seconds").value_name("N");
    let json = || {
        Arg::new("json")
            .long("json")
            .action(clap::ArgAction::SetTrue)
    };
    let demo = || {
        Arg::new("demo")
            .long("demo")
            .action(clap::ArgAction::SetTrue)
    };
    let mut command = Command::new("netglobe")
        .version(env!("CARGO_PKG_VERSION"))
        .subcommand(
            Command::new("replay")
                .arg(Arg::new("file").value_hint(clap::ValueHint::FilePath))
                .arg(json()),
        )
        .subcommand(Command::new("watch").arg(json()).arg(demo()).arg(seconds()))
        .subcommand(Command::new("top").arg(demo()).arg(seconds()))
        .subcommand(
            Command::new("dev")
                .subcommand(Command::new("capture").arg(seconds()).arg(json()))
                .subcommand(
                    Command::new("record")
                        .arg(seconds())
                        .arg(Arg::new("out").long("out").value_name("PATH")),
                ),
        )
        .subcommand(
            Command::new("diag").subcommand(
                Command::new("sockets").arg(json()).arg(
                    Arg::new("lsof")
                        .long("lsof")
                        .action(clap::ArgAction::SetTrue),
                ),
            ),
        )
        .subcommand(Command::new("geo").subcommand(Command::new("update")))
        .subcommand(
            Command::new("completions")
                .arg(Arg::new("shell").value_parser(["bash", "zsh", "fish"])),
        );
    generate(target, &mut command, "netglobe", &mut std::io::stdout());
    Ok(())
}
