//! Project sources, runtime sessions and local execution.
mod catalog;
mod command;
pub(crate) use command::Args as DirectoryArgs;
pub(crate) use review::Kind;
mod design;
mod docker;
mod driver;
mod environment;
mod evidence;
pub(crate) use evidence::inspect_record;
use std::io::IsTerminal;
mod pipeline;
mod protocol;
mod report;
pub(crate) use report::{history_keys, saved};
mod review;
mod run;
mod terminal;

/// Route directory setup, discovery and review. Run arguments come from the CLI.
pub(crate) fn run_project() -> Option<i32> {
    let argv = std::env::args_os()
        .map(|x| x.into_string().ok())
        .collect::<Option<Vec<_>>>()?;
    let args = match command::parse(&argv)? {
        Ok(a) => a,
        Err(e) => {
            let code = e.exit_code();
            if code != 0 && argv.iter().any(|s| s == "--json") {
                println!("{}", serde_json::json!({"exit":code,"error":e.to_string()}));
            } else {
                let _ = e.print();
            }
            return Some(code);
        }
    };
    Some(execute(args))
}
/// Execute validated directory arguments, preserving the runtime exit and output.
pub(crate) fn execute(args: DirectoryArgs) -> i32 {
    if args.no_color || std::env::var_os("NO_COLOR").is_some() {
        console::set_colors_enabled(false);
        console::set_colors_enabled_stderr(false);
    }
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        return 4;
    };
    // Directory runs enter before the normal CLI history scope.
    let (code, mut body) = match rt.block_on(crate::reporters::HISTORY_DB.scope(None, async {
        tokio::select! {
            response = command::execute(&args)=>response,
            _ = cancelled(), if args.action!="carousel"=>Err((4, "evaluation interrupted".into()))
        }
    })) {
        Ok(value) => value,
        Err((code, message)) => (code, serde_json::json!({"error":message,"exit":code})),
    };
    if args.history || !args.preview {
        report::hide_local_details(&mut body);
    }
    if args.json || !std::io::stdout().is_terminal() {
        println!("{body}")
    } else if body["status"] == "preview" {
        // The typed preview was rendered before conversion to JSON.
    } else if let Some(error) = body["error"].as_str() {
        use crate::cli::view::{Layout, Mark};
        eprintln!(
            "{}",
            Layout::stderr().status(Mark::Fail, &format!("Error  {error}"))
        );
    } else if !args.preview && body["next"] == "discover" {
        terminal::next(
            &format!("Ready in {} mode", report::safe(&body["mode"])),
            "agc discover",
        );
    } else if body["proposed"].is_number() && body["status"] == "review_required" {
        let noun = if body["proposed"] == 1 {
            "test"
        } else {
            "tests"
        };
        terminal::next(
            &format!("{} {noun} ready for review", body["proposed"]),
            "agc review",
        );
    } else if !args.preview && body["reviewed"] == true {
        terminal::next("Review complete", "agc carousel");
    } else if body["status"] == "review_required" && body["planned"].is_number() {
        let ui = crate::cli::view::Layout::stdout();
        println!(
            "{}\n  {}\n{}\n{}\n  {}",
            ui.status(crate::cli::view::Mark::Warn, "Review required"),
            ui.metadata(
                body["message"]
                    .as_str()
                    .unwrap_or("Check the current plan.")
            ),
            ui.field("Planned executions", &body["planned"].to_string(), None),
            ui.field("Started", "0", None),
            ui.command("agc review")
        );
    } else if !args.preview && (body["reviewed"] == false || body["status"] == "review_required") {
        println!("Review pending. Run agc review.");
    } else if !args.preview && body["stage"].is_string() {
        println!("Request pending. Run agc discover to review it.");
    } else if command::interactive(&args) && body["rotations"].is_array() {
        terminal::summary(&body);
    } else {
        println!("{}", report::text(&body));
    }
    code
}
mod attempt;
mod baseline;
mod score;

pub(crate) async fn cancelled() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! { _=term.recv()=>{}, _=tokio::signal::ctrl_c()=>{} }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
