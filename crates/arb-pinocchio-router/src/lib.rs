#![no_std]

#[cfg(all(
    not(test),
    not(feature = "bpf-entrypoint"),
    not(target_os = "solana"),
    not(target_arch = "bpf")
))]
extern crate std as _host_std;

#[cfg(test)]
extern crate std;

pub mod dex;
pub mod router;
pub mod wire;

#[cfg(any(feature = "bpf-entrypoint", target_os = "solana", target_arch = "bpf"))]
mod entrypoint {
    use pinocchio::{
        no_allocator, nostd_panic_handler, program_entrypoint, AccountView, Address,
        ProgramResult,
    };

    program_entrypoint!(process_instruction, 96);
    no_allocator!();
    nostd_panic_handler!();

    #[inline(never)]
    pub fn process_instruction(
        program_id: &Address,
        accounts: &mut [AccountView],
        instruction_data: &[u8],
    ) -> ProgramResult {
        crate::router::execute(program_id, accounts, instruction_data)
    }
}
