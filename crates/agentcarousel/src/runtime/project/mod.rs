//! Project sources, runtime sessions and local execution.
#![allow(dead_code)] // Internal modules are connected to the CLI in the next change.
mod catalog;
mod command;
mod design;
mod docker;
mod driver;
mod environment;
mod protocol;
mod review;

/// Route only the directory workflow. Let the existing parser handle legacy
/// configurations, replay, adapter flags and commands not belonging to it.
pub(crate) fn run_project() -> Option<i32> {
    use std::io::IsTerminal;
    let argv = std::env::args_os()
        .map(|x| x.into_string().ok())
        .collect::<Option<Vec<_>>>()?;
    let args = match command::parse(&argv)? {
        Ok(a) => a,
        Err(e) => {
            let code = e.exit_code();
            let _ = e.print();
            return Some(code);
        }
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .ok()?;
    let (code, body) = match rt.block_on(command::execute(&args)) {
        Ok(value) => value,
        Err((code, message)) => (code, serde_json::json!({"error":message,"exit":code})),
    };
    if args.json || !std::io::stdout().is_terminal() {
        println!("{body}")
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(&body).unwrap_or_default()
        );
    }
    Some(code)
}
mod attempt;
mod baseline;
mod score;
