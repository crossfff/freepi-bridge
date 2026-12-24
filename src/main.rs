mod bridge;
mod autostart;
mod cli;
mod config;
mod state;
mod update;

fn main() {
    // reqwest 0.13 ships without a rustls provider; ring keeps the build free of
    // aws-lc's cmake cross-compilation requirements.
    bridge::ensure_crypto_provider();

    config::apply();

    // Keep the resident bridge small on low-power Debian hosts; two workers
    // cover HTTP handling and streaming without one stack per host CPU.
    let worker_threads = std::env::var("TOKIO_WORKER_THREADS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|threads| *threads > 0)
        .unwrap_or(2);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .enable_all()
        .build()
        .expect("tokio runtime");
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = runtime.block_on(cli::run(argv));
    std::process::exit(code);
}
