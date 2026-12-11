#![no_std]
#![no_main]

use core::{
    arch::asm,
    panic::PanicInfo,
    ptr::{read_volatile, write_volatile},
};

type ByteOpt = Option<u8>;
type FbPtr = *mut u32;

const RP1_BASE: usize = 0x0000_001c_0000_0000;
const RP1_UART0_BASE: usize = RP1_BASE + 0x0003_0000;
const UART_DR: usize = 0x00;
const UART_FR: usize = 0x18;
const UART_LCRH: usize = 0x2c;
const UART_CR: usize = 0x30;

const UART_FR_RXFE: u32 = 1 << 4;
const UART_FR_TXFF: u32 = 1 << 5;
const UART_LCRH_WLEN_8BIT: u32 = 3 << 5;
const UART_CR_UARTEN: u32 = 1 << 0;
const UART_CR_TXE: u32 = 1 << 8;
const UART_CR_RXE: u32 = 1 << 9;

const SCREEN_W: usize = 1920;
const SCREEN_H: usize = 1080;

struct HdmiConsole {
    fb: FbPtr,
    width: usize,
    height: usize,
    pitch_pixels: usize,
    cursor_x: usize,
    cursor_y: usize,
}

static mut CONSOLE: HdmiConsole = HdmiConsole {
    fb: core::ptr::null_mut(),
    width: SCREEN_W,
    height: SCREEN_H,
    pitch_pixels: SCREEN_W,
    cursor_x: 16,
    cursor_y: 16,
};

const GRID_COLS: usize = 16;
const GRID_ROWS: usize = 16;
const BOX_SIZE: usize = 40;

const PALETTE: [u32; 8] = [
    0x0000_0000,
    0x00FF_FFFF,
    0x00FF_0000,
    0x0000_FF00,
    0x0000_00FF,
    0x00FF_FF00,
    0x0000_FFFF,
    0x00FF_00FF,
];

struct PixelEditor {
    cells: [[usize; GRID_COLS]; GRID_ROWS],
    selected_color: usize,
    grid_x: usize,
    grid_y: usize,
    palette_y: usize,
}

static mut EDITOR: PixelEditor = PixelEditor {
    cells: [[0; GRID_COLS]; GRID_ROWS],
    selected_color: 2,
    grid_x: 640,
    grid_y: 200,
    palette_y: 864,
};

const CURSOR_W: usize = 12;
const CURSOR_H: usize = 16;
const MOUSE_STEP: isize = 12;

const CURSOR_ROWS: [u32; CURSOR_H] = [
    0x00000001,
    0x00000009,
    0x00000029,
    0x000000A9,
    0x000002A9,
    0x00000AA9,
    0x00002AA9,
    0x0000AAA9,
    0x0002AAA9,
    0x000AAAA9,
    0x0002AA99,
    0x0000A6A9,
    0x000291A9,
    0x00029069,
    0x000A4019,
    0x00090001,
];

#[inline(always)]
fn cursor_pixel(row: usize, col: usize) -> u8 {
    ((CURSOR_ROWS[row] >> (col * 2)) & 0x3) as u8
}

struct MouseState {
    x: usize,
    y: usize,
    visible: bool,
    save_under: [[u32; CURSOR_W]; CURSOR_H],
}

static mut MOUSE: MouseState = MouseState {
    x: 660,
    y: 220,
    visible: false,
    save_under: [[0; CURSOR_W]; CURSOR_H],
};

unsafe fn dcache_clean_range(start: usize, len: usize) {
    let line_size = 64usize;
    let mut addr = start & !(line_size - 1);
    let end = start + len;

    while addr < end {
        asm!("dc cvac, {}", in(reg) addr, options(nostack));
        addr += line_size;
    }

    asm!("dsb sy", options(nostack));
}

fn uart_init() {
    unsafe {
        write_volatile((RP1_UART0_BASE + UART_CR) as *mut u32, 0);
        write_volatile(
            (RP1_UART0_BASE + UART_LCRH) as *mut u32,
            UART_LCRH_WLEN_8BIT,
        );
        write_volatile(
            (RP1_UART0_BASE + UART_CR) as *mut u32,
            UART_CR_UARTEN | UART_CR_TXE | UART_CR_RXE,
        );
    }
}

fn hdmi_init() {
    unsafe {
        CONSOLE.fb = 0x3f40_0000 as FbPtr;
        CONSOLE.width = 1920;
        CONSOLE.height = 1080;
        CONSOLE.pitch_pixels = 1920;

        let grid_w = GRID_COLS * BOX_SIZE;
        let grid_h = GRID_ROWS * BOX_SIZE;

        EDITOR.grid_x = (CONSOLE.width - grid_w) / 2;
        EDITOR.grid_y = (CONSOLE.height - grid_h - 80) / 2;
        EDITOR.palette_y = EDITOR.grid_y + grid_h + 24;

        MOUSE.x = EDITOR.grid_x + 20;
        MOUSE.y = EDITOR.grid_y + 20;

        fb_fill_rect(0, 0, CONSOLE.width, CONSOLE.height, 0x0000_0000);
    }
}

unsafe fn mouse_hide() {
    if !MOUSE.visible || CONSOLE.fb.is_null() {
        return;
    }

    for row in 0..CURSOR_H {
        let py = MOUSE.y + row;

        if py >= CONSOLE.height {
            break;
        }

        let row_ptr = CONSOLE.fb.add(py * CONSOLE.pitch_pixels + MOUSE.x);

        for col in 0..CURSOR_W {
            if MOUSE.x + col >= CONSOLE.width {
                break;
            }

            if cursor_pixel(row, col) != 0 {
                write_volatile(row_ptr.add(col), MOUSE.save_under[row][col]);
            }
        }

        dcache_clean_range(row_ptr as usize, CURSOR_W * 4);
    }

    MOUSE.visible = false;
}

unsafe fn mouse_show() {
    if MOUSE.visible || CONSOLE.fb.is_null() {
        return;
    }

    for row in 0..CURSOR_H {
        let py = MOUSE.y + row;

        if py >= CONSOLE.height {
            break;
        }

        let row_ptr = CONSOLE.fb.add(py * CONSOLE.pitch_pixels + MOUSE.x);

        for col in 0..CURSOR_W {
            if MOUSE.x + col >= CONSOLE.width {
                break;
            }

            MOUSE.save_under[row][col] = read_volatile(row_ptr.add(col));

            match cursor_pixel(row, col) {
                1 => write_volatile(row_ptr.add(col), 0x0000_0000),
                2 => write_volatile(row_ptr.add(col), 0x00FF_FFFF),
                _ => {}
            }
        }

        dcache_clean_range(row_ptr as usize, CURSOR_W * 4);
    }

    MOUSE.visible = true;
}

unsafe fn mouse_move(dx: isize, dy: isize) {
    mouse_hide();

    let max_x = CONSOLE.width.saturating_sub(CURSOR_W) as isize;
    let max_y = CONSOLE.height.saturating_sub(CURSOR_H) as isize;

    MOUSE.x = (MOUSE.x as isize + dx).clamp(0, max_x) as usize;
    MOUSE.y = (MOUSE.y as isize + dy).clamp(0, max_y) as usize;

    mouse_show();
}

unsafe fn fb_fill_rect(
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    color: u32,
) {
    if CONSOLE.fb.is_null() {
        return;
    }

    for row in 0..h {
        let py = y + row;

        if py >= CONSOLE.height {
            break;
        }

        let row_ptr = CONSOLE.fb.add(py * CONSOLE.pitch_pixels + x);

        for col in 0..w {
            if x + col >= CONSOLE.width {
                break;
            }

            write_volatile(row_ptr.add(col), color);
        }

        dcache_clean_range(row_ptr as usize, w * 4);
    }
}

unsafe fn draw_pixel_box(col: usize, row: usize) {
    let px = EDITOR.grid_x + col * BOX_SIZE;
    let py = EDITOR.grid_y + row * BOX_SIZE;
    let color_idx = EDITOR.cells[row][col];
    let fill_color = PALETTE[color_idx];

    fb_fill_rect(px, py, BOX_SIZE, BOX_SIZE, 0x0033_3333);
    fb_fill_rect(
        px + 2,
        py + 2,
        BOX_SIZE - 4,
        BOX_SIZE - 4,
        fill_color,
    );
}

unsafe fn draw_palette_bar() {
    for (i, &color) in PALETTE.iter().enumerate() {
        let bx = EDITOR.grid_x + i * (BOX_SIZE + 8);

        let border = if EDITOR.selected_color == i {
            0x00FF_FFFF
        } else {
            0x0044_4444
        };

        fb_fill_rect(bx, EDITOR.palette_y, BOX_SIZE, BOX_SIZE, border);
        fb_fill_rect(
            bx + 4,
            EDITOR.palette_y + 4,
            BOX_SIZE - 8,
            BOX_SIZE - 8,
            color,
        );
    }
}

unsafe fn draw_entire_grid() {
    mouse_hide();

    for r in 0..GRID_ROWS {
        for c in 0..GRID_COLS {
            draw_pixel_box(c, r);
        }
    }

    draw_palette_bar();
    mouse_show();
}

unsafe fn handle_mouse_click() {
    let mx = MOUSE.x;
    let my = MOUSE.y;

    let grid_w = GRID_COLS * BOX_SIZE;
    let grid_h = GRID_ROWS * BOX_SIZE;

    if mx >= EDITOR.grid_x
        && mx < EDITOR.grid_x + grid_w
        && my >= EDITOR.grid_y
        && my < EDITOR.grid_y + grid_h
    {
        let col = (mx - EDITOR.grid_x) / BOX_SIZE;
        let row = (my - EDITOR.grid_y) / BOX_SIZE;

        mouse_hide();

        if EDITOR.cells[row][col] == EDITOR.selected_color {
            EDITOR.cells[row][col] = 0;
        } else {
            EDITOR.cells[row][col] = EDITOR.selected_color;
        }

        draw_pixel_box(col, row);
        mouse_show();
        return;
    }

    if my >= EDITOR.palette_y && my < EDITOR.palette_y + BOX_SIZE {
        for i in 0..PALETTE.len() {
            let bx = EDITOR.grid_x + i * (BOX_SIZE + 8);

            if mx >= bx && mx < bx + BOX_SIZE {
                mouse_hide();
                EDITOR.selected_color = i;
                draw_palette_bar();
                mouse_show();
                return;
            }
        }
    }
}

fn uart_write_hex32(val: u32) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    uart_write_uart_only("0x");

    for shift in (0..8).rev() {
        let nibble = ((val >> (shift * 4)) & 0xF) as usize;
        uart_write_byte_uart_only(HEX[nibble]);
    }
}

unsafe fn export_sprite_to_uart() {
    uart_write_uart_only("\r\n// --- Exported 16x16 Sprite ---\r\n");
    uart_write_uart_only("const SPRITE: [[u32; 16]; 16] = [\r\n");

    for r in 0..GRID_ROWS {
        uart_write_uart_only("    [");

        for c in 0..GRID_COLS {
            let color = PALETTE[EDITOR.cells[r][c]];
            uart_write_hex32(color);

            if c + 1 < GRID_COLS {
                uart_write_uart_only(", ");
            }
        }

        uart_write_uart_only("],\r\n");
    }

    uart_write_uart_only("];\r\n");
}

unsafe fn editor_handle_input(byte: u8) {
    match byte {
        b'w' | b'W' | b'A' => mouse_move(0, -MOUSE_STEP),
        b's' | b'S' | b'B' => mouse_move(0, MOUSE_STEP),
        b'a' | b'D' => mouse_move(-MOUSE_STEP, 0),
        b'd' | b'C' => mouse_move(MOUSE_STEP, 0),

        b' ' | b'\r' | b'\n' => handle_mouse_click(),

        b'1'..=b'8' => {
            mouse_hide();
            EDITOR.selected_color = (byte - b'1') as usize;
            draw_palette_bar();
            mouse_show();
        }

        b'c' => {
            EDITOR.cells = [[0; GRID_COLS]; GRID_ROWS];
            draw_entire_grid();
        }

        b'e' | b'E' => export_sprite_to_uart(),

        _ => {}
    }
}

fn hdmi_draw_char(c: u8) {
    unsafe {
        if CONSOLE.fb.is_null() {
            return;
        }

        if c == b'\r' {
            CONSOLE.cursor_x = 16;
            return;
        }

        if c == b'\n' {
            CONSOLE.cursor_x = 16;
            CONSOLE.cursor_y += 16;

            if CONSOLE.cursor_y + 16 >= CONSOLE.height {
                CONSOLE.cursor_y = 16;
            }

            return;
        }

        let glyph = get_glyph_8x8(c);

        for (row, &bits) in glyph.iter().enumerate() {
            for col in 0..8 {
                let color = if (bits >> col) & 1 != 0 {
                    0x00FF_FFFF
                } else {
                    0x0000_0000
                };

                for dy in 0..2 {
                    for dx in 0..2 {
                        let px = CONSOLE.cursor_x + (col * 2) + dx;
                        let py = CONSOLE.cursor_y + (row * 2) + dy;
                        let offset = py * CONSOLE.pitch_pixels + px;

                        write_volatile(CONSOLE.fb.add(offset), color);
                    }
                }
            }

            let row_ptr = CONSOLE.fb.add(
                (CONSOLE.cursor_y + row * 2) * CONSOLE.pitch_pixels
                    + CONSOLE.cursor_x,
            );

            dcache_clean_range(row_ptr as usize, 16 * 4);

            let row_ptr2 = CONSOLE.fb.add(
                (CONSOLE.cursor_y + row * 2 + 1) * CONSOLE.pitch_pixels
                    + CONSOLE.cursor_x,
            );

            dcache_clean_range(row_ptr2 as usize, 16 * 4);
        }

        CONSOLE.cursor_x += 16;

        if CONSOLE.cursor_x + 16 >= CONSOLE.width {
            CONSOLE.cursor_x = 16;
            CONSOLE.cursor_y += 16;

            if CONSOLE.cursor_y + 16 >= CONSOLE.height {
                CONSOLE.cursor_y = 16;
            }
        }
    }
}

fn uart_write_byte_uart_only(byte: u8) {
    while unsafe {
        read_volatile((RP1_UART0_BASE + UART_FR) as *const u32)
    } & UART_FR_TXFF
        != 0
    {}

    unsafe {
        write_volatile(
            (RP1_UART0_BASE + UART_DR) as *mut u32,
            byte as u32,
        );
    }
}

fn uart_write_uart_only(s: &str) {
    for byte in s.bytes() {
        uart_write_byte_uart_only(byte);
    }
}

fn uart_write_byte(byte: u8) {
    uart_write_byte_uart_only(byte);
    hdmi_draw_char(byte);
}

fn uart_write_str(s: &str) {
    for byte in s.bytes() {
        uart_write_byte(byte);
    }
}

fn uart_try_read_byte() -> ByteOpt {
    unsafe {
        if (read_volatile((RP1_UART0_BASE + UART_FR) as *const u32)
            & UART_FR_RXFE)
            != 0
        {
            None
        } else {
            Some(
                (read_volatile((RP1_UART0_BASE + UART_DR) as *const u32)
                    & 0xFF) as u8,
            )
        }
    }
}

unsafe fn dtb_read_be32(ptr: *const u8, offset: usize) -> u32 {
    let a = read_volatile(ptr.add(offset)) as u32;
    let b = read_volatile(ptr.add(offset + 1)) as u32;
    let c = read_volatile(ptr.add(offset + 2)) as u32;
    let d = read_volatile(ptr.add(offset + 3)) as u32;

    (a << 24) | (b << 16) | (c << 8) | d
}

unsafe fn dtb_string_eq(
    base: *const u8,
    offset: usize,
    max: usize,
    expected: &str,
) -> bool {
    let mut len = 0;

    while len < max && read_volatile(base.add(offset + len)) != 0 {
        len += 1;
    }

    let bytes = core::slice::from_raw_parts(base.add(offset), len);

    core::str::from_utf8(bytes)
        .map(|s| s == expected)
        .unwrap_or(false)
}

unsafe fn dtb_print_string(
    base: *const u8,
    offset: usize,
    max: usize,
) -> usize {
    let mut len = 0;

    while len < max && read_volatile(base.add(offset + len)) != 0 {
        len += 1;
    }

    let bytes = core::slice::from_raw_parts(base.add(offset), len);

    if let Ok(value) = core::str::from_utf8(bytes) {
        uart_write_uart_only(value);
    }

    len + 1
}

unsafe fn dtb_scan(device_tree: u64) {
    let dtb = device_tree as *const u8;

    let total_size = dtb_read_be32(dtb, 4) as usize;
    let structure_offset = dtb_read_be32(dtb, 8) as usize;
    let strings_offset = dtb_read_be32(dtb, 12) as usize;
    let strings_size = dtb_read_be32(dtb, 32) as usize;
    let structure_size = dtb_read_be32(dtb, 36) as usize;

    if dtb_read_be32(dtb, 0) != 0xD00DFEED
        || total_size < 40
        || structure_offset > total_size
        || strings_offset > total_size
        || structure_size > total_size - structure_offset
        || strings_size > total_size - strings_offset
    {
        uart_write_uart_only("\r\n[DTB SCAN ERROR] Invalid DTB bounds\r\n");
        return;
    }

    let structure = dtb.add(structure_offset);
    let strings = dtb.add(strings_offset);

    let mut cursor = 0usize;
    let mut depth = 0usize;

    uart_write_uart_only("\r\n[DTB SCAN START]\r\n");

    while cursor + 4 <= structure_size {
        let token = dtb_read_be32(structure, cursor);
        cursor += 4;

        match token {
            1 => {
                let start = cursor;
                let mut len = 0usize;

                while cursor + len < structure_size
                    && read_volatile(structure.add(cursor + len)) != 0
                {
                    len += 1;
                }

                if cursor + len >= structure_size {
                    break;
                }

                uart_write_uart_only("\r\n[NODE ");
                uart_write_hex32(depth as u32);
                uart_write_uart_only("] ");

                dtb_print_string(structure, start, len);

                cursor = (cursor + len + 1 + 3) & !3;
                depth += 1;
            }

            2 => {
                if depth > 0 {
                    depth -= 1;
                }
            }

            3 => {
                if cursor + 8 > structure_size {
                    break;
                }

                let length = dtb_read_be32(structure, cursor) as usize;
                let name_offset = dtb_read_be32(structure, cursor + 4) as usize;
                cursor += 8;

                if length > structure_size.saturating_sub(cursor)
                    || name_offset >= strings_size
                {
                    break;
                }

                let property_names = [
                    "compatible",
                    "reg",
                    "status",
                    "model",
                    "device_type",
                ];

                let mut property_name = "";

                for candidate in property_names {
                    if dtb_string_eq(
                        strings,
                        name_offset,
                        strings_size - name_offset,
                        candidate,
                    ) {
                        property_name = candidate;
                        break;
                    }
                }

                if !property_name.is_empty() {
                    uart_write_uart_only("  ");
                    uart_write_uart_only(property_name);
                    uart_write_uart_only(": ");

                    if property_name == "compatible" {
                        let mut pos = 0usize;

                        while pos < length {
                            let used = dtb_print_string(
                                structure,
                                cursor + pos,
                                length - pos,
                            );

                            if used == 0 || used > length - pos {
                                break;
                            }

                            pos += used;

                            if pos < length {
                                uart_write_uart_only(", ");
                            }
                        }
                    } else if property_name == "status"
                        || property_name == "model"
                        || property_name == "device_type"
                    {
                        dtb_print_string(structure, cursor, length);
                    } else {
                        let mut pos = 0usize;

                        while pos + 4 <= length {
                            uart_write_uart_only("0x");
                            uart_write_hex32(
                                dtb_read_be32(structure, cursor + pos),
                            );
                            uart_write_uart_only(" ");
                            pos += 4;
                        }

                        while pos < length {
                            uart_write_uart_only("0x");
                            uart_write_hex32(
                                read_volatile(structure.add(cursor + pos)) as u32,
                            );
                            uart_write_uart_only(" ");
                            pos += 1;
                        }
                    }

                    uart_write_uart_only("\r\n");
                }

                cursor = (cursor + length + 3) & !3;
            }

            4 => {}

            9 => {
                uart_write_uart_only("\r\n[DTB SCAN COMPLETE]\r\n");
                return;
            }

            _ => {
                uart_write_uart_only("\r\n[DTB SCAN ERROR] ");
                uart_write_hex32(token);
                uart_write_uart_only("\r\n");
                return;
            }
        }
    }

    uart_write_uart_only("\r\n[DTB SCAN STOPPED]\r\n");
}

#[no_mangle]
pub extern "C" fn kernel_main(device_tree: u64) -> ! {
    uart_init();

    if device_tree == 0 {
        uart_write_str("\r\n[DTB] NULL POINTER\r\n");

        loop {
            core::hint::spin_loop();
        }
    }

    let dtb = device_tree as *const u32;

    uart_write_str("\r\n[DTB] Address: ");
    uart_write_hex32((device_tree >> 32) as u32);
    uart_write_hex32(device_tree as u32);

    uart_write_str("\r\n[DTB] Structure offset: ");
    uart_write_hex32(unsafe {
        read_volatile(dtb.add(2)).swap_bytes()
    });

    uart_write_str("\r\n[DTB] Strings offset: ");
    uart_write_hex32(unsafe {
        read_volatile(dtb.add(3)).swap_bytes()
    });

    uart_write_str("\r\n[DTB] Structure size: ");
    uart_write_hex32(unsafe {
        read_volatile(dtb.add(9)).swap_bytes()
    });

    uart_write_str("\r\n[DTB] Strings size: ");
    uart_write_hex32(unsafe {
        read_volatile(dtb.add(8)).swap_bytes()
    });

    uart_write_str("\r\n[DTB] Magic: ");
    uart_write_hex32(unsafe {
        read_volatile(dtb).swap_bytes()
    });

    uart_write_str("\r\n[DTB] Total size: ");
    uart_write_hex32(unsafe {
        read_volatile(dtb.add(1)).swap_bytes()
    });

    uart_write_str("\r\n");

    uart_write_uart_only("\r\n[BOOT] RP1 UART0 Online at 0x1C_0003_0000!\r\n");

    unsafe {
        dtb_scan(device_tree);
    }

    hdmi_init();

    uart_write_str("--- RPi5 Pixel Editor + Mouse Ready ---\r\n");
    uart_write_str(
        "Move: w/a/s/d | Click: Space | Color: 1-8 | Clear: c | Export: e\r\n",
    );

    unsafe {
        draw_entire_grid();
    }

    loop {
        if let Some(byte) = uart_try_read_byte() {
            unsafe {
                editor_handle_input(byte);
            }
        }

        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    uart_write_str("\r\n!!! KERNEL PANIC OCCURRED !!!\r\n");

    loop {
        unsafe {
            asm!("wfe", options(nomem, nostack, preserves_flags));
        }
    }
}

fn get_glyph_8x8(c: u8) -> [u8; 8] {
    match c {
        b' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'!' => [0x18, 0x3C, 0x3C, 0x18, 0x18, 0x00, 0x18, 0x00],
        b'+' => [0x00, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x00, 0x00],
        b'-' => [0x00, 0x00, 0x00, 0x7E, 0x7E, 0x00, 0x00, 0x00],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18],
        b'/' => [0x60, 0x30, 0x18, 0x0C, 0x06, 0x00, 0x00, 0x00],
        b':' => [0x00, 0x18, 0x18, 0x00, 0x00, 0x18, 0x18, 0x00],
        b'[' => [0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0x00],
        b']' => [0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0x00],
        b'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7E, 0x00],
        b'|' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'0' => [0x3C, 0x66, 0x76, 0x7E, 0x6E, 0x66, 0x3C, 0x00],
        b'1' => [0x18, 0x1C, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00],
        b'3' => [0x3C, 0x66, 0x60, 0x38, 0x60, 0x66, 0x3C, 0x00],
        b'5' => [0x7E, 0x06, 0x3E, 0x60, 0x60, 0x66, 0x3C, 0x00],
        b'8' => [0x3C, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x3C, 0x00],
        b'B' => [0x3E, 0x66, 0x66, 0x3E, 0x66, 0x66, 0x3E, 0x00],
        b'C' => [0x3C, 0x66, 0x06, 0x06, 0x06, 0x66, 0x3C, 0x00],
        b'D' => [0x1E, 0x36, 0x66, 0x66, 0x66, 0x36, 0x1E, 0x00],
        b'E' => [0x7E, 0x06, 0x06, 0x3E, 0x06, 0x06, 0x7E, 0x00],
        b'F' => [0x7E, 0x06, 0x06, 0x3E, 0x06, 0x06, 0x06, 0x00],
        b'I' => [0x3C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        b'K' => [0x66, 0x36, 0x1E, 0x0E, 0x1E, 0x36, 0x66, 0x00],
        b'L' => [0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x7E, 0x00],
        b'M' => [0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x00],
        b'N' => [0x66, 0x6E, 0x7E, 0x76, 0x66, 0x66, 0x66, 0x00],
        b'O' => [0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'P' => [0x3E, 0x66, 0x66, 0x3E, 0x06, 0x06, 0x06, 0x00],
        b'R' => [0x3E, 0x66, 0x66, 0x3E, 0x1E, 0x36, 0x66, 0x00],
        b'S' => [0x3C, 0x66, 0x06, 0x3C, 0x60, 0x66, 0x3C, 0x00],
        b'T' => [0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'a' => [0x00, 0x00, 0x3C, 0x60, 0x7C, 0x66, 0x7C, 0x00],
        b'c' => [0x00, 0x00, 0x3C, 0x06, 0x06, 0x06, 0x3C, 0x00],
        b'd' => [0x60, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x7C, 0x00],
        b'e' => [0x00, 0x00, 0x3C, 0x66, 0x7E, 0x06, 0x3C, 0x00],
        b'f' => [0x38, 0x6C, 0x0C, 0x3E, 0x0C, 0x0C, 0x0C, 0x00],
        b'i' => [0x18, 0x00, 0x1C, 0x18, 0x18, 0x18, 0x3C, 0x00],
        b'k' => [0x06, 0x06, 0x36, 0x1E, 0x0E, 0x1E, 0x36, 0x00],
        b'l' => [0x1C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        b'm' => [0x00, 0x00, 0x36, 0x7F, 0x6B, 0x6B, 0x63, 0x00],
        b'n' => [0x00, 0x00, 0x3E, 0x66, 0x66, 0x66, 0x66, 0x00],
        b'o' => [0x00, 0x00, 0x3C, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'p' => [0x00, 0x00, 0x3C, 0x66, 0x66, 0x3E, 0x06, 0x06],
        b'r' => [0x00, 0x00, 0x3E, 0x66, 0x06, 0x06, 0x06, 0x00],
        b's' => [0x00, 0x00, 0x3C, 0x06, 0x3C, 0x60, 0x3E, 0x00],
        b't' => [0x0C, 0x0C, 0x3E, 0x0C, 0x0C, 0x6C, 0x38, 0x00],
        b'u' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x7C, 0x00],
        b'v' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        b'w' => [0x00, 0x00, 0x63, 0x6B, 0x6B, 0x7F, 0x36, 0x00],
        b'x' => [0x00, 0x00, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x00],
        b'y' => [0x00, 0x00, 0x66, 0x66, 0x7C, 0x60, 0x3C, 0x00],
        _ => [0x7E, 0x42, 0x42, 0x42, 0x42, 0x42, 0x7E, 0x00],
    }
}
