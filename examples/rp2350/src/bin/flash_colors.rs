//! Flashing-colours test pattern for a Pico 2 / Pico 2 W breadboard:
//! SCK GP2, MOSI GP3, RES GP6, DC GP7, CS GP8 (the HuzBoy bring-up wiring).
//! Cycles full-screen colours once a second, with a label and a corner
//! marker so you can check orientation and mirroring.
//!
//! USB serial: logs progress; send `b` to reboot into BOOTSEL for reflashing.
//!
//!     cargo run --release --bin flash_colors
#![no_std]
#![no_main]

use embedded_graphics::mono_font::{ascii::FONT_10X20, MonoTextStyle};
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{PrimitiveStyle, Rectangle};
use embedded_graphics::text::Text;
use embedded_hal_bus::spi::ExclusiveDevice;
use fugit::RateExtU32;
use hal::clocks::Clock;
use hal::gpio::{OutputDriveStrength, OutputSlewRate};
use jd9853::{Config, Jd9853, Orientation};
use panic_halt as _;
use rp235x_hal as hal;
use usb_device::{class_prelude::*, prelude::*};
use usbd_serial::SerialPort;

#[link_section = ".start_block"]
#[used]
pub static IMAGE_DEF: hal::block::ImageDef = hal::block::ImageDef::secure_exe();

const XTAL_FREQ_HZ: u32 = 12_000_000;

/// USB serial console: logging plus a `b` command to reboot into BOOTSEL.
struct Console<'a> {
    dev: UsbDevice<'a, hal::usb::UsbBus>,
    serial: SerialPort<'a, hal::usb::UsbBus>,
}

impl Console<'_> {
    fn poll(&mut self) {
        if self.dev.poll(&mut [&mut self.serial]) {
            let mut buf = [0u8; 16];
            if let Ok(n) = self.serial.read(&mut buf) {
                if buf[..n].contains(&b'b') {
                    hal::reboot::reboot(
                        hal::reboot::RebootKind::BootSel { picoboot_disabled: false, msd_disabled: false },
                        hal::reboot::RebootArch::Normal,
                    );
                }
            }
        }
    }
    fn log(&mut self, msg: &str) {
        let mut b = msg.as_bytes();
        let mut tries = 0;
        while !b.is_empty() && tries < 1000 {
            self.poll();
            match self.serial.write(b) {
                Ok(n) => b = &b[n..],
                Err(_) => tries += 1,
            }
        }
        let _ = self.serial.write(b"\r\n");
        self.poll();
    }
    /// Keep USB alive while waiting.
    fn wait_ms(&mut self, timer: &hal::Timer<hal::timer::CopyableTimer0>, ms: u64) {
        let end = timer.get_counter().ticks() + ms * 1000;
        while timer.get_counter().ticks() < end {
            self.poll();
        }
    }
}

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

    let usb_bus = UsbBusAllocator::new(hal::usb::UsbBus::new(
        pac.USB,
        pac.USB_DPRAM,
        clocks.usb_clock,
        true,
        &mut pac.RESETS,
    ));
    let serial = SerialPort::new(&usb_bus);
    let dev = UsbDeviceBuilder::new(&usb_bus, UsbVidPid(0x2e8a, 0x000a))
        .strings(&[StringDescriptors::default()
            .manufacturer("jd9853")
            .product("JD9853 flash_colors")
            .serial_number("JD9853")])
        .unwrap()
        .device_class(2)
        .build();
    let mut con = Console { dev, serial };
    // Let the host enumerate before the first (slow) screen fill.
    con.wait_ms(&timer, 2000);
    con.log("flash_colors: start");

    let sio = hal::Sio::new(pac.SIO);
    let pins = hal::gpio::Pins::new(pac.IO_BANK0, pac.PADS_BANK0, sio.gpio_bank0, &mut pac.RESETS);

    // Hand-wired breadboard: slow edges and low drive so SCK ringing can't
    // double-clock the panel, and a 1 MHz clock (same as the C bring-up test).
    let mut sck = pins.gpio2.into_function::<hal::gpio::FunctionSpi>();
    let mut mosi = pins.gpio3.into_function::<hal::gpio::FunctionSpi>();
    let mut dc = pins.gpio7.into_push_pull_output();
    let mut cs = pins.gpio8.into_push_pull_output();
    let mut rst = pins.gpio6.into_push_pull_output();
    sck.set_slew_rate(OutputSlewRate::Slow);
    sck.set_drive_strength(OutputDriveStrength::TwoMilliAmps);
    mosi.set_slew_rate(OutputSlewRate::Slow);
    mosi.set_drive_strength(OutputDriveStrength::TwoMilliAmps);
    dc.set_slew_rate(OutputSlewRate::Slow);
    dc.set_drive_strength(OutputDriveStrength::TwoMilliAmps);
    cs.set_slew_rate(OutputSlewRate::Slow);
    cs.set_drive_strength(OutputDriveStrength::TwoMilliAmps);
    rst.set_slew_rate(OutputSlewRate::Slow);
    rst.set_drive_strength(OutputDriveStrength::TwoMilliAmps);

    let spi_bus = hal::spi::Spi::<_, _, _, 8>::new(pac.SPI0, (mosi, sck)).init(
        &mut pac.RESETS,
        clocks.peripheral_clock.freq(),
        1_000_000u32.Hz(),
        embedded_hal::spi::MODE_0,
    );
    let spi = ExclusiveDevice::new(spi_bus, cs, timer).unwrap();

    let mut display = Jd9853::new(spi, dc, Some(rst), Config::default().orientation(Orientation::Portrait));
    match display.init(&mut timer) {
        Ok(()) => con.log("init ok"),
        Err(_) => con.log("init FAILED"),
    }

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
            let ok = display.clear(bg).is_ok()
                && {
                    let style = MonoTextStyle::new(&FONT_10X20, fg);
                    Text::new(name, Point::new(20, h / 2), style).draw(&mut display).is_ok()
                        && Text::new("JD9853 Rust", Point::new(20, h / 2 + 30), style).draw(&mut display).is_ok()
                }
                // top-left marker: shows where (0, 0) is
                && Rectangle::new(Point::zero(), Size::new(24, 24))
                    .into_styled(PrimitiveStyle::with_fill(fg))
                    .draw(&mut display)
                    .is_ok()
                // 1-pixel frame: shows whether the edges/offsets line up
                && Rectangle::new(Point::zero(), Size::new(w as u32, h as u32))
                    .into_styled(PrimitiveStyle::with_stroke(fg, 1))
                    .draw(&mut display)
                    .is_ok();
            con.log(name);
            if !ok {
                con.log("  draw error");
            }
            con.wait_ms(&timer, 1000);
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
