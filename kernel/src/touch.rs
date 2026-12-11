
use core::ptr::{read_volatile, write_volatile};

const GPIO_BASE: usize = 0xFE200000;
const GPIO_GPFSEL0: usize = GPIO_BASE;

const I2C_BASE: usize = 0xFE804000;
const I2C_C: usize = I2C_BASE;
const I2C_S: usize = I2C_BASE + 0x04;
const I2C_DLEN: usize = I2C_BASE + 0x08;
const I2C_A: usize = I2C_BASE + 0x0C;
const I2C_FIFO: usize = I2C_BASE + 0x10;
const I2C_DIV: usize = I2C_BASE + 0x14;
const I2C_DEL: usize = I2C_BASE + 0x18;
const I2C_CLKT: usize = I2C_BASE + 0x1C;

const C_I2CEN: u32 = 1 << 15;
const C_ST: u32 = 1 << 7;
const C_CLEAR: u32 = 3 << 4;
const C_READ: u32 = 1;

const S_TA: u32 = 1 << 0;
const S_DONE: u32 = 1 << 1;
const S_TXW: u32 = 1 << 2;
const S_RXR: u32 = 1 << 5;
const S_TXD: u32 = 1 << 4;
const S_RXD: u32 = 1 << 6;
const S_ERR: u32 = 1 << 8;
const S_CLKT: u32 = 1 << 9;

const GT911_ADDR: u32 = 0x14;
const GT911_STATUS: u16 = 0x814E;
const GT911_POINT1: u16 = 0x8150;

#[derive(Clone, Copy, Default)]
pub struct TouchPoint {
    pub x: u16,
    pub y: u16,
    pub id: u8,
    pub pressed: bool,
}

pub struct Touch {
    pub initialized: bool,
}

impl Touch {
    pub const fn new() -> Self {
        Self {
            initialized: false,
        }
    }

    unsafe fn write_reg(addr: u16, value: u8) {
        write_volatile(I2C_S as *mut u32, S_DONE | S_ERR | S_CLKT);
        write_volatile(I2C_A as *mut u32, GT911_ADDR);
        write_volatile(I2C_DLEN as *mut u32, 3);
        write_volatile(I2C_FIFO as *mut u32, (addr >> 8) as u32);
        write_volatile(I2C_FIFO as *mut u32, (addr & 0xFF) as u32);
        write_volatile(I2C_FIFO as *mut u32, value as u32);
        write_volatile(I2C_C as *mut u32, C_I2CEN | C_ST);

        let mut timeout = 1_000_000;

        while read_volatile(I2C_S as *const u32) & S_DONE == 0 {
            timeout -= 1;
            if timeout == 0 {
                break;
            }
        }

        write_volatile(I2C_C as *mut u32, C_I2CEN | C_CLEAR);
    }

    unsafe fn read_regs(addr: u16, buffer: &mut [u8]) -> bool {
        write_volatile(I2C_S as *mut u32, S_DONE | S_ERR | S_CLKT);
        write_volatile(I2C_A as *mut u32, GT911_ADDR);
        write_volatile(I2C_DLEN as *mut u32, 2);
        write_volatile(I2C_FIFO as *mut u32, (addr >> 8) as u32);
        write_volatile(I2C_FIFO as *mut u32, (addr & 0xFF) as u32);
        write_volatile(I2C_C as *mut u32, C_I2CEN | C_ST);

        let mut timeout = 1_000_000;

        while read_volatile(I2C_S as *const u32) & S_DONE == 0 {
            timeout -= 1;
            if timeout == 0 {
                return false;
            }
        }

        write_volatile(I2C_S as *mut u32, S_DONE);
        write_volatile(I2C_DLEN as *mut u32, buffer.len() as u32);
        write_volatile(I2C_C as *mut u32, C_I2CEN | C_ST | C_READ);

        let mut index = 0;
        timeout = 1_000_000;

        while index < buffer.len() {
            let status = read_volatile(I2C_S as *const u32);

            if status & S_RXD != 0 {
                buffer[index] = read_volatile(I2C_FIFO as *const u32) as u8;
                index += 1;
                timeout = 1_000_000;
            } else {
                timeout -= 1;
                if timeout == 0 {
                    return false;
                }
            }
        }

        timeout = 1_000_000;

        while read_volatile(I2C_S as *const u32) & S_DONE == 0 {
            timeout -= 1;
            if timeout == 0 {
                return false;
            }
        }

        write_volatile(I2C_C as *mut u32, C_I2CEN | C_CLEAR);
        true
    }

    pub unsafe fn init(&mut self) -> bool {
        write_volatile(I2C_DIV as *mut u32, 1500);
        write_volatile(I2C_DEL as *mut u32, 0x00300030);
        write_volatile(I2C_CLKT as *mut u32, 64);
        write_volatile(I2C_C as *mut u32, C_I2CEN);

        self.initialized = true;
        true
    }

    pub unsafe fn poll(&self) -> Option<TouchPoint> {
        if !self.initialized {
            return None;
        }

        let mut status = [0u8; 1];

        if !Self::read_regs(GT911_STATUS, &mut status) {
            return None;
        }

        if status[0] & 0x80 == 0 {
            return None;
        }

        let count = status[0] & 0x0F;

        if count == 0 {
            Self::write_reg(GT911_STATUS, 0);
            return None;
        }

        let mut data = [0u8; 8];

        if !Self::read_regs(GT911_POINT1, &mut data) {
            return None;
        }

        Self::write_reg(GT911_STATUS, 0);

        Some(TouchPoint {
            x: u16::from_le_bytes([data[1], data[2]]),
            y: u16::from_le_bytes([data[3], data[4]]),
            id: data[0] >> 4,
            pressed: true,
        })
    }
}
