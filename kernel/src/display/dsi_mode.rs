
pub const DSI_WIDTH: usize = 720;
pub const DSI_HEIGHT: usize = 1280;

pub const DSI_PIXEL_CLOCK_HZ: u32 = 70_000_000;

pub const H_FRONT_PORCH: u32 = 40;
pub const H_SYNC_WIDTH: u32 = 20;
pub const H_BACK_PORCH: u32 = 20;

pub const V_FRONT_PORCH: u32 = 30;
pub const V_SYNC_WIDTH: u32 = 10;
pub const V_BACK_PORCH: u32 = 4;

pub const H_TOTAL: u32 =
    DSI_WIDTH as u32
    + H_FRONT_PORCH
    + H_SYNC_WIDTH
    + H_BACK_PORCH;

pub const V_TOTAL: u32 =
    DSI_HEIGHT as u32
    + V_FRONT_PORCH
    + V_SYNC_WIDTH
    + V_BACK_PORCH;

pub const DSI_LANES: u8 = 2;
pub const DSI_BITS_PER_PIXEL: usize = 24;

pub const DSI_FRAMEBUFFER_BYTES: usize =
    DSI_WIDTH * DSI_HEIGHT * 4;

pub const DSI_RGB565_FRAMEBUFFER_BYTES: usize =
    DSI_WIDTH * DSI_HEIGHT * 2;

pub const DSI_FRAMEBUFFER_STRIDE: usize =
    DSI_WIDTH * 4;
