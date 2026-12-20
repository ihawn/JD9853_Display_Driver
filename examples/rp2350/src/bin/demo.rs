//! JD9853 demo for a Raspberry Pi Pico 2 (RP2350), wired like the HuzBoy:
//! SCK GP2, MOSI GP3, RES GP6, CS GP7, DC GP8. Draws colour bars, a frame
//! and some text in landscape.
//!
//!     cargo run --release --bin demo# with the Pico in BOOTSEL mode and picotool installed
#![no_std]
#![no_main]

use embedded_graphics::mono_font::{ascii::FONT_10X20, MonoTextStyle};
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{PrimitiveStyle, Rectangle};
use embedded_graphics::text::Text;
use embedded_hal_bus::spi::ExclusiveDevice;
use fugit::RateExtU32;
use jd9853::{Config, Jd9853, Orientation};
use panic_halt as _;
use rp235x_hal as hal;
use hal::clocks::Clock;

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
    let spi_bus = hal::spi::Spi::<_, _, _, 8>::new(pac.SPI0, (mosi, sck)).init(
        &mut pac.RESETS,
        clocks.peripheral_clock.freq(),
        37_500_000u32.Hz(),
        embedded_hal::spi::MODE_0,
    );
    let cs = pins.gpio7.into_push_pull_output();
    let dc = pins.gpio8.into_push_pull_output();
    let rst = pins.gpio6.into_push_pull_output();
    let spi = ExclusiveDevice::new(spi_bus, cs, timer).unwrap();

    let config = Config::default().orientation(Orientation::LandscapeFlipped);
    let mut display = Jd9853::new(spi, dc, Some(rst), config);
    display.init(&mut timer).unwrap();

    let (w, h) = (display.width() as u32, display.height() as u32);
    let bars = [
        Rgb565::WHITE,
        Rgb565::YELLOW,
        Rgb565::CYAN,
        Rgb565::GREEN,
        Rgb565::MAGENTA,
        Rgb565::RED,
        Rgb565::BLUE,
        Rgb565::BLACK,
    ];
    let bw = w / bars.len() as u32;
    for (i, c) in bars.iter().enumerate() {
        Rectangle::new(Point::new((i as u32 * bw) as i32, 0), Size::new(bw, h / 2))
            .into_styled(PrimitiveStyle::with_fill(*c))
            .draw(&mut display)
            .unwrap();
    }
    Rectangle::new(Point::zero(), Size::new(w, h))
        .into_styled(PrimitiveStyle::with_stroke(Rgb565::RED, 2))
        .draw(&mut display)
        .unwrap();
    let style = MonoTextStyle::new(&FONT_10X20, Rgb565::WHITE);
    Text::new("JD9853 driver", Point::new(20, (h * 3 / 4) as i32), style)
        .draw(&mut display)
        .unwrap();

    loop {
        hal::arch::wfi();
    }
}

#[link_section = ".bi_entries"]
#[used]
pub static PICOTOOL_ENTRIES: [hal::binary_info::EntryAddr; 3] = [
    hal::binary_info::rp_cargo_bin_name!(),
    hal::binary_info::rp_cargo_version!(),
    hal::binary_info::rp_program_description!(c"JD9853 display demo"),
];
