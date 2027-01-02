#![allow(clippy::result_large_err)]

mod agent;
mod cli;
#[cfg(test)]
mod cli_reference;
mod codegen;
mod commands;
mod env_registry;
mod feedback;
mod linker;
mod lsp;
#[cfg(test)]
mod naming;
mod pipeline;
mod setup;
mod telemetry;

use clap::FromArgMatches;
use cli::{Cli, Command};

/// Verification and compilation recurse deeply over nested expressions on
/// the caller's stack. The default 8 MiB main-thread stack overflows at
/// modest nesting depth (measured: branch nesting ~12-20, pure arithmetic
/// ~50 — see docs/analysis/2026-11-30-nested-branch-composition.md), so the
/// whole command dispatch runs on a worker thread with a large stack, the
/// same approach rustc takes.
///
/// Size choice — 256 MiB, deliberately not larger: the reservation is
/// virtual and committed lazily, but it counts against address-space limits
/// (RLIMIT_AS), and the MCP orchestration caps child-process virtual memory
/// at 1 GiB — a 1 GiB reservation made even trivial verifications fail to
/// spawn there. 256 MiB covers every depth the constraint budget still
/// allows to a verdict (measured: depth-500 arithmetic completes; deeper
/// input degrades to the clean `constraint_budget_exceeded` diagnostic
/// rather than needing more stack).
const WORKER_STACK_SIZE: usize = 256 * 1024 * 1024;

/// `MUMEI_WORKER_STACK_SIZE` overrides the reservation in bytes. Memory-
/// constrained sandboxes (the reservation counts against RLIMIT_AS) can
/// lower it at the cost of maximum verifiable nesting depth; deeper than
/// the reduced stack allows degrades to the constraint-budget or a stack
/// overflow abort rather than a wrong verdict.
fn worker_stack_size() -> usize {
    let Ok(raw) = std::env::var("MUMEI_WORKER_STACK_SIZE") else {
        return WORKER_STACK_SIZE;
    };
    match raw.trim().parse::<usize>() {
        Ok(size) if size >= 1024 * 1024 => size,
        _ => {
            eprintln!(
                "warning: ignoring MUMEI_WORKER_STACK_SIZE={raw:?} (need a byte count >= 1 MiB); using the default"
            );
            WORKER_STACK_SIZE
        }
    }
}

fn main() {
    miette::set_hook(Box::new(|_| {
        Box::new(
            miette::GraphicalReportHandler::new().with_theme(miette::GraphicalTheme::unicode()),
        )
    }))
    .ok();

    telemetry::init_telemetry();

    let matches = cli::command_with_workflow_help().get_matches();
    let runtime_capture =
        cli::RuntimeInputCapture::capture_process_env().with_verify_matches(&matches);
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());

    // Whether the caller expects a machine-readable verdict on stdout —
    // a spawn failure must still produce one there (docs/CLI.md contract),
    // or orchestrators parsing stdout see an empty, unexplained exit.
    let json_mode = matches!(&cli.command, Some(Command::Verify { json: true, .. }));

    let stack_size = worker_stack_size();
    let worker = match std::thread::Builder::new()
        .name("mumei-worker".into())
        .stack_size(stack_size)
        .spawn(move || run(cli, runtime_capture))
    {
        Ok(worker) => worker,
        Err(error) => {
            let message = format!("cannot start the verification worker thread: {error}");
            eprintln!("error: {message}");
            eprintln!(
                "  the {} MiB stack reservation plus the process baseline (~100-130 MiB for the binary, LLVM and Z3) must fit the memory limit (ulimit -v / RLIMIT_AS);",
                stack_size / (1024 * 1024)
            );
            eprintln!(
                "  raise the limit above that total, or lower the reservation with MUMEI_WORKER_STACK_SIZE (bytes)."
            );
            if json_mode {
                let payload = serde_json::json!({
                    "status": "internal_error",
                    "verified": 0,
                    "failed": 0,
                    "unverifiable": 0,
                    "skipped": 0,
                    "skipped_clauses": 0,
                    "escalation_candidates": 0,
                    "infra_errors": 1,
                    "exit_code": crate::commands::verify::EXIT_INTERNAL_ERROR,
                    "diagnostics": [{
                        "code": "internal_error",
                        "severity": "error",
                        "atom": "",
                        "message": message,
                        "tags": [],
                    }],
                    "warnings": [],
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).unwrap_or_default()
                );
            }
            std::process::exit(crate::commands::verify::EXIT_INTERNAL_ERROR);
        }
    };
    if let Err(payload) = worker.join() {
        std::panic::resume_unwind(payload);
    }
}

fn run(cli: Cli, runtime_capture: cli::RuntimeInputCapture) {
    match cli.command {
        Some(Command::Evidence { command }) => commands::evidence::run(command),
        Some(Command::NativeBundle { command }) => commands::native_bundle::run(command),
        Some(command @ Command::Build { .. }) => commands::build::cmd_build_command(command),
        Some(command @ Command::Verify { .. }) => {
            commands::verify::cmd_verify_command(command, runtime_capture)
        }
        Some(Command::Config { json, all }) => commands::config::cmd_config(json, all),
        Some(Command::Check { input }) => commands::check::cmd_check(&input),
        Some(Command::Erosion {
            candidate,
            baseline,
            json,
            format,
            enable_vacuity_check,
        }) => {
            let format = if json {
                cli::ErosionFormat::Json
            } else {
                format
            };
            let exit_code =
                commands::erosion::cmd_erosion(&candidate, &baseline, format, enable_vacuity_check);
            if exit_code != 0 {
                std::process::exit(exit_code);
            }
        }
        Some(Command::Init { name }) => commands::init::cmd_init(&name),
        Some(Command::Inspect { input, ai, format }) => {
            if let Some(ref file) = input {
                commands::inspect::cmd_inspect_file(file, ai, &format);
            } else {
                commands::inspect::cmd_inspect();
            }
        }
        Some(Command::InspectContract {
            input,
            format,
            baseline,
        }) => {
            commands::inspect_contract::cmd_inspect_contract(&input, &format, baseline.as_deref());
        }
        Some(Command::InspectSourceHir { input, format }) => {
            commands::inspect_source_hir::cmd_inspect_source_hir(&input, &format);
        }
        Some(Command::InspectClaimGraph {
            input,
            format,
            chain_coverage,
            proof_cert,
            native_bundle_record,
            runtime_observation,
        }) => {
            commands::inspect_claim_graph::cmd_inspect_claim_graph(
                &input,
                &format,
                &chain_coverage,
                &proof_cert,
                &native_bundle_record,
                &runtime_observation,
            );
        }
        Some(Command::Setup { force }) => setup::run(force),
        Some(Command::Add {
            dep,
            version,
            emitter,
            path,
            force,
        }) => match (emitter, dep) {
            (Some(name), _) => commands::add::cmd_add_emitter(&name, path.as_deref(), force),
            (None, Some(dep)) => {
                // clap's `requires = "emitter"` does not fire once the
                // positional dependency is present, so reject the emitter-only
                // flags here instead of dropping them silently.
                if path.is_some() || force {
                    eprintln!(
                        "❌ Error: --path and --force apply to `mumei add --emitter <name>` only."
                    );
                    std::process::exit(1);
                }
                commands::add::cmd_add(&dep, version.as_deref())
            }
            (None, None) => {
                eprintln!("Usage: mumei add <dep> | mumei add --emitter <name> [--path <path>]");
                std::process::exit(1);
            }
        },
        Some(Command::Publish {
            proof_only,
            allow_lean_verified,
        }) => commands::publish::cmd_publish(proof_only, allow_lean_verified),
        Some(Command::List) => commands::list::cmd_list(),
        Some(Command::Lsp) => lsp::run(),
        Some(Command::Repl) => commands::repl::cmd_repl(),
        Some(Command::Doc {
            input,
            output,
            format,
        }) => commands::doc::cmd_doc(&input, &output, &format),
        Some(Command::InferEffects { input }) => commands::infer::cmd_infer_effects(&input),
        Some(Command::InferContracts { input }) => commands::infer::cmd_infer_contracts(&input),
        Some(Command::VerifyCert {
            cert,
            input,
            allow_lean_verified,
            strict,
            require_z3_match,
            toolchain_pin,
            evidence_pin,
            runtime_policy,
            json,
        }) => commands::verify_cert::cmd_verify_cert(
            &cert,
            &input,
            allow_lean_verified,
            strict,
            require_z3_match,
            commands::verify_cert::VerifyCertPins {
                toolchain_pin: toolchain_pin.as_deref(),
                evidence_pin: evidence_pin.as_deref(),
                runtime_policy: runtime_policy.as_deref(),
            },
            json,
        ),
        Some(Command::ProofStore { command }) => commands::proof_store::cmd_proof_store(command),
        Some(Command::ExecutionLog { command }) => {
            commands::execution_log::cmd_execution_log(command)
        }
        Some(Command::Claims {
            input,
            cert,
            allow_lean_verified,
            format,
            out_dir,
            assurance_rendering,
            trust_inventory,
            trust_baseline,
            trust_approvals,
            observations,
            chain_coverage,
            external_check_claim,
            require_dual_checker,
            controls,
            max_mutants,
            require_discriminating,
            require_complete,
            require_grade,
            require_evidence_acceptance,
            require_evidence_consumer_trust_inputs,
            reference_time,
        }) => commands::claims::cmd_claims(
            &input,
            commands::claims::ClaimsOptions {
                cert_arg: cert.as_deref(),
                allow_lean_verified,
                format: &format,
                out_dir: &out_dir,
                assurance_rendering: assurance_rendering.as_deref(),
                trust_inventory,
                trust_baseline: trust_baseline.as_deref(),
                trust_approvals: trust_approvals.as_deref(),
                observations: observations.as_deref(),
                chain_coverage: &chain_coverage,
                external_check_claim: &external_check_claim,
                require_dual_checker: &require_dual_checker,
                controls_enabled: controls,
                max_mutants,
                require_discriminating,
                require_complete,
                require_grade: require_grade.as_deref(),
                require_evidence_acceptance: &require_evidence_acceptance,
                require_evidence_consumer_trust_inputs: &require_evidence_consumer_trust_inputs,
                reference_time: reference_time.as_deref(),
            },
        ),
        Some(Command::Controls {
            input,
            json,
            max_mutants,
            atom,
        }) => {
            let exit_code =
                commands::controls::cmd_controls(&input, json, max_mutants, atom.as_deref());
            if exit_code != 0 {
                std::process::exit(exit_code);
            }
        }
        Some(Command::Observe {
            input,
            harvest,
            json,
            atom,
        }) => {
            let exit_code = commands::observe::cmd_observe(&input, &harvest, json, atom.as_deref());
            if exit_code != 0 {
                std::process::exit(exit_code);
            }
        }
        Some(Command::Charter { command }) => commands::charter::cmd_charter(command),
        Some(Command::Run {
            input,
            emit,
            output,
            allow_lean_verified,
            args,
        }) => commands::run::cmd_run(&input, &emit, output.as_deref(), allow_lean_verified, &args),
        None => {
            if let Some(ref input) = cli.input {
                commands::build::cmd_build_default(input, &cli.output);
            } else {
                eprintln!("Usage: mumei <COMMAND> or mumei <input.mm>");
                eprintln!("  build   Verify + compile (default)");
                eprintln!("  verify  Z3 formal verification only");
                eprintln!("  check   Parse + resolve only (fast syntax check)");
                eprintln!("  run     Build and run a mumei program as a native binary");
                eprintln!("  init    Generate a new project template");
                eprintln!("  setup   Download & configure Z3 + LLVM toolchain");
                eprintln!("  add     Add a dependency to mumei.toml, or install an emitter plugin (--emitter)");
                eprintln!("  lsp     Start Language Server Protocol server");
                eprintln!("  repl    Interactive REPL (Read-Eval-Print Loop)");
                eprintln!("  doc     Generate documentation from source comments");
                eprintln!("  inspect Inspect development environment");
                eprintln!("Run `mumei --help` for full usage.");
                std::process::exit(1);
            }
        }
    }

    telemetry::shutdown_telemetry();
}
