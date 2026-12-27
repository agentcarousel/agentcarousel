//! Project sources, runtime sessions and local execution.
mod catalog;
mod command;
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
mod review;
mod run;

/// Route only the directory workflow. Let the existing parser handle legacy
/// configurations, replay, adapter flags and commands not belonging to it.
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
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .ok()?;
    let (code, mut body) = match rt.block_on(async {
        tokio::select! {
            response = command::execute(&args)=>response,
            _ = cancelled()=>Err((4, "evaluation interrupted".into()))
        }
    }) {
        Ok(value) => value,
        Err((code, message)) => (code, serde_json::json!({"error":message,"exit":code})),
    };
    if args.history || !args.preview || !args.json {
        report::hide_local_details(&mut body);
    }
    if args.json || !std::io::stdout().is_terminal() {
        println!("{body}")
    } else if !args.preview && body["next"] == "discover" {
        println!(
            "Initialized in {} mode. Run agc discover.",
            body["mode"].as_str().unwrap_or_default()
        );
    } else if body["status"] == "review_required" {
        let noun = if body["proposed"] == 1 {
            "case"
        } else {
            "cases"
        };
        println!("Proposed {} test {noun}. Run agc review.", body["proposed"]);
    } else if !args.preview && body["reviewed"] == true {
        println!("Review complete. Run agc carousel.");
    } else {
        println!("{}", report::text(&body));
    }
    Some(code)
}
mod attempt;
mod baseline;
mod score;

async fn cancelled() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! { _=term.recv()=>{}, _=tokio::signal::ctrl_c()=>{} }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
