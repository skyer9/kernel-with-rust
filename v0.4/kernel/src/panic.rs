use core::panic::PanicInfo;

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    crate::arch::cpu::disable_interrupts();
    println!("\n[KERNEL PANIC] {info}");
    crate::drivers::uart_pl011::Pl011::flush();
    crate::bsp::power::halt_on_error()
}
