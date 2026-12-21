/* Must match ../boot/memory.x and saab_core::update::MAX_IMAGE. */
MEMORY {
  BOOTLOADER_STATE : ORIGIN = 0x10006000, LENGTH = 4K
  FLASH            : ORIGIN = 0x10007000, LENGTH = 512K
  DFU              : ORIGIN = 0x10087000, LENGTH = 516K
  RAM              : ORIGIN = 0x20000000, LENGTH = 264K
}

__bootloader_state_start = ORIGIN(BOOTLOADER_STATE) - 0x10000000;
__bootloader_state_end = __bootloader_state_start + LENGTH(BOOTLOADER_STATE);
__bootloader_dfu_start = ORIGIN(DFU) - 0x10000000;
__bootloader_dfu_end = __bootloader_dfu_start + LENGTH(DFU);
