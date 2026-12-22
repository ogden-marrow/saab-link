//! The memory helpers the compiler calls from core 1's loop, replaced with copies that run from RAM.
//!
//! The standard ones run from flash. While core 0 is busy there, one call can outlast the ADC's
//! 12 microsecond buffer. Volatile access stops the compiler turning these loops into calls to themselves.

#[unsafe(no_mangle)]
#[unsafe(link_section = ".data.ram")]
unsafe extern "C" fn __aeabi_memcpy4(to: *mut u32, from: *const u32, bytes: usize) {
    unsafe {
        let words = bytes / 4;
        for i in 0..words {
            to.add(i).write_volatile(from.add(i).read_volatile());
        }
        for i in words * 4..bytes {
            to.cast::<u8>().add(i).write_volatile(from.cast::<u8>().add(i).read_volatile());
        }
    }
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".data.ram")]
unsafe extern "C" fn __aeabi_memcpy8(to: *mut u32, from: *const u32, bytes: usize) {
    unsafe { __aeabi_memcpy4(to, from, bytes) }
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".data.ram")]
unsafe extern "C" fn __aeabi_memclr4(to: *mut u32, bytes: usize) {
    unsafe {
        let words = bytes / 4;
        for i in 0..words {
            to.add(i).write_volatile(0);
        }
        for i in words * 4..bytes {
            to.cast::<u8>().add(i).write_volatile(0);
        }
    }
}
