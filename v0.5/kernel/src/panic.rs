use core::panic::PanicInfo;

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    crate::smp::begin_fatal_error();
    println!("\n[KERNEL PANIC] {info}");
    println!(
        "  where  : core {}, task `{}`",
        crate::arch::cpu::core_id(),
        crate::task::current_name()
    );
    crate::drivers::uart_pl011::Pl011::flush();
    crate::bsp::power::halt_on_error()
}
