//! Flashing-colours test pattern for a Pico 2 / Pico 2 W breadboard:
//! SCK GP2, MOSI GP3, RES GP6, DC GP7, CS GP8 (the HuzBoy bring-up wiring).
//! Cycles full-screen colours once a second, with a label and a corner
//! marker so you can check orientation and mirroring.
//!
//!     cargo run --release --bin flash_colors
#![no_std]
#![no_main]

use embedded_graphics::mono_font::{ascii::FONT_10X20, MonoTextStyle};
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{PrimitiveStyle, Rectangle};
use embedded_graphics::text::Text;
use embedded_hal::delay::DelayNs;
use embedded_hal_bus::spi::ExclusiveDevice;
use fugit::RateExtU32;
use hal::clocks::Clock;
use jd9853::{Config, Jd9853, Orientation};
use panic_halt as _;
use rp235x_hal as hal;

#[link_section = ".start_block"]
#[used]
pub static IMAGE_DEF: hal::block::ImageDef = hal::block::ImageDef::secure_exe();

const XTAL_FREQ_HZ: u32 = 12_000_000;

#[hal::entry]
fn main() -> ! {
    let mut pac = hal::pac::Peripherals::take().unwrap();
    let mut watchdog = hal::Watchdog::new(pac.WATCHDOG);
    let clocks = hal::clocks::init_clocks_and_plls(
        XTAL_FREQ_HZ,
        pac.XOSC,
        pac.CLOCKS,
        pac.PLL_SYS,
        pac.PLL_USB,
        &mut pac.RESETS,
        &mut watchdog,
    )
    .unwrap();
    let mut timer = hal::Timer::new_timer0(pac.TIMER0, &mut pac.RESETS, &clocks);
    let sio = hal::Sio::new(pac.SIO);
    let pins = hal::gpio::Pins::new(pac.IO_BANK0, pac.PADS_BANK0, sio.gpio_bank0, &mut pac.RESETS);

    let sck = pins.gpio2.into_function::<hal::gpio::FunctionSpi>();
    let mosi = pins.gpio3.into_function::<hal::gpio::FunctionSpi>();
    // Breadboard wires: keep the clock modest.
    let spi_bus = hal::spi::Spi::<_, _, _, 8>::new(pac.SPI0, (mosi, sck)).init(
        &mut pac.RESETS,
        clocks.peripheral_clock.freq(),
        4_000_000u32.Hz(),
        embedded_hal::spi::MODE_0,
    );
    let dc = pins.gpio7.into_push_pull_output();
    let cs = pins.gpio8.into_push_pull_output();
    let rst = pins.gpio6.into_push_pull_output();
    let spi = ExclusiveDevice::new(spi_bus, cs, timer).unwrap();

    let mut display = Jd9853::new(spi, dc, Some(rst), Config::default().orientation(Orientation::Portrait));
    display.init(&mut timer).unwrap();

    let colors: [(Rgb565, &str, Rgb565); 6] = [
        (Rgb565::RED, "RED", Rgb565::WHITE),
        (Rgb565::GREEN, "GREEN", Rgb565::BLACK),
        (Rgb565::BLUE, "BLUE", Rgb565::WHITE),
        (Rgb565::YELLOW, "YELLOW", Rgb565::BLACK),
        (Rgb565::WHITE, "WHITE", Rgb565::BLACK),
        (Rgb565::BLACK, "BLACK", Rgb565::WHITE),
    ];
    let (w, h) = (display.width() as i32, display.height() as i32);
    loop {
        for &(bg, name, fg) in colors.iter() {
            display.clear(bg).unwrap();
            let style = MonoTextStyle::new(&FONT_10X20, fg);
            Text::new(name, Point::new(20, h / 2), style).draw(&mut display).unwrap();
            Text::new("JD9853 Rust", Point::new(20, h / 2 + 30), style).draw(&mut display).unwrap();
            // top-left marker: shows where (0, 0) is
            Rectangle::new(Point::zero(), Size::new(24, 24))
                .into_styled(PrimitiveStyle::with_fill(fg))
                .draw(&mut display)
                .unwrap();
            // 1-pixel frame: shows whether the edges/offsets line up
            Rectangle::new(Point::zero(), Size::new(w as u32, h as u32))
                .into_styled(PrimitiveStyle::with_stroke(fg, 1))
                .draw(&mut display)
                .unwrap();
            timer.delay_ms(1000);
        }
    }
}

#[link_section = ".bi_entries"]
#[used]
pub static PICOTOOL_ENTRIES: [hal::binary_info::EntryAddr; 3] = [
    hal::binary_info::rp_cargo_bin_name!(),
    hal::binary_info::rp_cargo_version!(),
    hal::binary_info::rp_program_description!(c"JD9853 flashing colours test"),
];
