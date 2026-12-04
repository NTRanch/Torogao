//! Print the demo scenario's trace — the determinism twin-run gate
//! runs this binary twice and diffs the outputs byte for byte.

use std::process::ExitCode;

fn main() -> ExitCode {
    match actor_machine::demo_scenario() {
        Ok(machine) => {
            print!("{}", machine.trace_text());
            println!("trace-hash {:016x}", machine.trace_hash());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("demo scenario failed: {e}");
            ExitCode::FAILURE
        }
    }
}
