//! `no_std` driver for the **JD9853** TFT display controller, built on
//! [`embedded-hal`] 1.0.
//!
//! The JD9853 is found on small IPS modules such as the 2.01" 240x296 panel
//! (also 1.47" and 1.83" variants). It speaks the usual MIPI-DCS style command
//! set over a 4-wire SPI bus (SCK, MOSI, CS, D/C) plus an optional reset line.
//!
//! Extracted from the HuzBoy handheld firmware, where it drives a 2.01" 240x296
//! module from an RP2350 at ~42 MHz SPI.
//!
//! ```ignore
//! use jd9853::{Config, Jd9853, Orientation};
//!
//! let config = Config::default().orientation(Orientation::LandscapeFlipped);
//! let mut display = Jd9853::new(spi_device, dc_pin, Some(rst_pin), config);
//! display.init(&mut delay)?;
//! display.fill_screen(0x0000)?;                    // black (RGB565)
//! display.fill_rect(10, 10, 50, 20, 0xF800)?;   // red rectangle
//! ```
//!
//! With the default `graphics` feature, [`Jd9853`] also implements
//! `embedded_graphics_core::draw_target::DrawTarget<Color = Rgb565>`.
//!
//! [`embedded-hal`]: https://docs.rs/embedded-hal/1
#![no_std]
#![deny(missing_docs)]

use embedded_hal::delay::DelayNs;
use embedded_hal::digital::OutputPin;
use embedded_hal::spi::SpiDevice;

#[cfg(feature = "graphics")]
mod graphics;
mod init;

pub use init::InitSequence;

/// Native (portrait) width of the panel in pixels.
pub const NATIVE_WIDTH: u16 = 240;
/// Native (portrait) height of the panel in pixels.
pub const NATIVE_HEIGHT: u16 = 296;
/// Height of the controller's frame memory. The 296-row panel sits in a
/// 320-row GRAM, so mirrored orientations need a 24-line offset.
pub const GRAM_HEIGHT: u16 = 320;

/// DCS command bytes used by the driver.
pub mod cmd {
    /// Software reset
    pub const SWRESET: u8 = 0x01;
    /// Enter sleep mode
    pub const SLPIN: u8 = 0x10;
    /// Exit sleep mode (needs 120 ms before the next command)
    pub const SLPOUT: u8 = 0x11;
    /// Display inversion off
    pub const INVOFF: u8 = 0x20;
    /// Display inversion on
    pub const INVON: u8 = 0x21;
    /// Display off
    pub const DISPOFF: u8 = 0x28;
    /// Display on
    pub const DISPON: u8 = 0x29;
    /// Column address set
    pub const CASET: u8 = 0x2A;
    /// Row address set
    pub const RASET: u8 = 0x2B;
    /// Memory write
    pub const RAMWR: u8 = 0x2C;
    /// Tearing effect line off
    pub const TEOFF: u8 = 0x34;
    /// Tearing effect line on
    pub const TEON: u8 = 0x35;
    /// Memory data access control (rotation / mirroring / BGR)
    pub const MADCTL: u8 = 0x36;
    /// Interface pixel format
    pub const COLMOD: u8 = 0x3A;
}

/// Panel orientation. Landscape modes swap width and height (296x240).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Orientation {
    /// Native portrait, 240x296.
    #[default]
    Portrait,
    /// Portrait rotated 180 degrees.
    PortraitFlipped,
    /// Landscape, 296x240.
    Landscape,
    /// Landscape rotated 180 degrees.
    LandscapeFlipped,
}

impl Orientation {
    /// MADCTL bits (MY/MX/MV) for this orientation, without the BGR bit.
    ///
    /// The 2.01" 240x296 module's scan direction is mirrored relative to the
    /// usual MIPI default, so the unmirrored landscape mode is MV alone.
    /// `Landscape` and `LandscapeFlipped` are verified on hardware; the
    /// portrait values follow from them but have not been checked on a panel.
    pub const fn madctl(self) -> u8 {
        match self {
            Orientation::Portrait => 0x40,         // MX
            Orientation::PortraitFlipped => 0x80,  // MY
            Orientation::Landscape => 0x20,        // MV
            Orientation::LandscapeFlipped => 0xE0, // MV | MX | MY
        }
    }

    /// True for the 296x240 orientations.
    pub const fn is_landscape(self) -> bool {
        matches!(self, Orientation::Landscape | Orientation::LandscapeFlipped)
    }

    /// Default (x, y) GRAM offset for a 296-row panel in a 320-row GRAM:
    /// whenever the row order is reversed (MY), the visible area starts 24
    /// lines in (on the x axis in landscape, where MV swaps the axes).
    pub const fn default_offset(self) -> (u16, u16) {
        let gap = GRAM_HEIGHT - NATIVE_HEIGHT;
        match self {
            Orientation::Portrait => (0, 0),
            Orientation::PortraitFlipped => (0, gap),
            Orientation::Landscape => (0, 0),
            Orientation::LandscapeFlipped => (gap, 0),
        }
    }
}

/// Driver configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Panel orientation.
    pub orientation: Orientation,
    /// Panel colour order is BGR (true for the common 2.01" modules).
    pub bgr: bool,
    /// Invert colours (some IPS panels need this to show correct colours).
    pub invert: bool,
    /// GRAM offset override (x, y). `None` uses [`Orientation::default_offset`].
    pub offset: Option<(u16, u16)>,
    /// Panel size in native portrait orientation (width, height).
    pub size: (u16, u16),
    /// Register initialisation sequence.
    pub init: InitSequence,
    /// Raw MADCTL value (MY/MX/MV bits) replacing the orientation's, for
    /// panels mounted or scanned differently. The BGR bit is still taken from
    /// `bgr`.
    pub madctl: Option<u8>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            orientation: Orientation::Portrait,
            bgr: true,
            invert: false,
            offset: None,
            size: (NATIVE_WIDTH, NATIVE_HEIGHT),
            init: InitSequence::Minimal,
            madctl: None,
        }
    }
}

impl Config {
    /// Set the orientation.
    pub const fn orientation(mut self, o: Orientation) -> Self {
        self.orientation = o;
        self
    }
    /// Set BGR colour order.
    pub const fn bgr(mut self, bgr: bool) -> Self {
        self.bgr = bgr;
        self
    }
    /// Set colour inversion.
    pub const fn invert(mut self, invert: bool) -> Self {
        self.invert = invert;
        self
    }
    /// Override the GRAM offset (x, y) for the current orientation.
    pub const fn offset(mut self, x: u16, y: u16) -> Self {
        self.offset = Some((x, y));
        self
    }
    /// Set the native (portrait) panel size, for modules other than 240x296.
    pub const fn size(mut self, width: u16, height: u16) -> Self {
        self.size = (width, height);
        self
    }
    /// Override the MADCTL rotation bits (see [`Config::madctl`]).
    pub const fn madctl(mut self, madctl: u8) -> Self {
        self.madctl = Some(madctl);
        self
    }
    /// Choose the register init sequence.
    pub const fn init_sequence(mut self, init: InitSequence) -> Self {
        self.init = init;
        self
    }
}

/// Driver error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error<SpiE, PinE> {
    /// SPI bus error.
    Spi(SpiE),
    /// D/C pin error.
    Pin(PinE),
    /// Reset pin error.
    ResetPin,
    /// Drawing area is outside the screen or empty.
    OutOfBounds,
}

/// JD9853 display driver.
///
/// - `SPI`: an [`SpiDevice`] (it owns chip select). Mode 0, up to ~40-60 MHz
///   in practice.
/// - `DC`: data/command pin (low = command, high = data).
/// - `RST`: optional reset pin (active low).
pub struct Jd9853<SPI, DC, RST> {
    spi: SPI,
    dc: DC,
    rst: Option<RST>,
    config: Config,
}

type Result<T, SPI, DC> = core::result::Result<
    T,
    Error<
        <SPI as embedded_hal::spi::ErrorType>::Error,
        <DC as embedded_hal::digital::ErrorType>::Error,
    >,
>;

/// Pixels buffered per SPI write when filling or streaming.
const CHUNK_PIXELS: usize = 64;

impl<SPI, DC, RST> Jd9853<SPI, DC, RST>
where
    SPI: SpiDevice,
    DC: OutputPin,
    RST: OutputPin,
{
    /// Create the driver. Call [`init`](Self::init) before drawing.
    pub fn new(spi: SPI, dc: DC, rst: Option<RST>, config: Config) -> Self {
        Jd9853 {
            spi,
            dc,
            rst,
            config,
        }
    }

    /// Release the bus and pins.
    pub fn release(self) -> (SPI, DC, Option<RST>) {
        (self.spi, self.dc, self.rst)
    }

    /// Current configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Width in the current orientation.
    pub fn width(&self) -> u16 {
        if self.config.orientation.is_landscape() {
            self.config.size.1
        } else {
            self.config.size.0
        }
    }

    /// Height in the current orientation.
    pub fn height(&self) -> u16 {
        if self.config.orientation.is_landscape() {
            self.config.size.0
        } else {
            self.config.size.1
        }
    }

    /// Hardware reset (if a reset pin was given), software reset, register
    /// init, orientation, clear to black, display on. Takes about 400 ms.
    pub fn init(&mut self, delay: &mut impl DelayNs) -> Result<(), SPI, DC> {
        if let Some(rst) = self.rst.as_mut() {
            rst.set_high().map_err(|_| Error::ResetPin)?;
            delay.delay_ms(5);
            rst.set_low().map_err(|_| Error::ResetPin)?;
            delay.delay_ms(10);
            rst.set_high().map_err(|_| Error::ResetPin)?;
            delay.delay_ms(120);
        }
        self.command(cmd::SWRESET, &[])?;
        delay.delay_ms(150);
        for step in self.config.init.steps() {
            self.command(step.cmd, step.data)?;
            if step.delay_ms > 0 {
                delay.delay_ms(step.delay_ms as u32);
            }
        }
        self.apply_orientation()?;
        self.fill_screen(0x0000)?;
        self.command(cmd::DISPON, &[])?;
        delay.delay_ms(20);
        Ok(())
    }

    /// Send a raw command with optional parameter bytes.
    pub fn command(&mut self, command: u8, data: &[u8]) -> Result<(), SPI, DC> {
        self.dc.set_low().map_err(Error::Pin)?;
        self.spi.write(&[command]).map_err(Error::Spi)?;
        if !data.is_empty() {
            self.dc.set_high().map_err(Error::Pin)?;
            self.spi.write(data).map_err(Error::Spi)?;
        }
        Ok(())
    }

    /// Change orientation at runtime. Clears any offset or MADCTL override.
    pub fn set_orientation(&mut self, orientation: Orientation) -> Result<(), SPI, DC> {
        self.config.orientation = orientation;
        self.config.offset = None;
        self.config.madctl = None;
        self.apply_orientation()
    }

    /// Turn colour inversion on or off.
    pub fn set_invert(&mut self, invert: bool) -> Result<(), SPI, DC> {
        self.config.invert = invert;
        self.command(if invert { cmd::INVON } else { cmd::INVOFF }, &[])
    }

    /// Override the GRAM offset (x, y) in the current orientation.
    pub fn set_offset(&mut self, x: u16, y: u16) {
        self.config.offset = Some((x, y));
    }

    fn apply_orientation(&mut self) -> Result<(), SPI, DC> {
        let rot = self
            .config
            .madctl
            .map(|m| m & !0x08)
            .unwrap_or(self.config.orientation.madctl());
        let m = rot | if self.config.bgr { 0x08 } else { 0 };
        self.command(cmd::MADCTL, &[m])?;
        self.command(
            if self.config.invert {
                cmd::INVON
            } else {
                cmd::INVOFF
            },
            &[],
        )
    }

    fn offset(&self) -> (u16, u16) {
        self.config
            .offset
            .unwrap_or_else(|| self.config.orientation.default_offset())
    }

    /// Set the drawing window (inclusive coordinates) and start a memory
    /// write. Follow with [`write_pixels`](Self::write_pixels) or
    /// [`write_raw`](Self::write_raw) for exactly (x1-x0+1)*(y1-y0+1) pixels.
    pub fn set_window(&mut self, x0: u16, y0: u16, x1: u16, y1: u16) -> Result<(), SPI, DC> {
        if x0 > x1 || y0 > y1 || x1 >= self.width() || y1 >= self.height() {
            return Err(Error::OutOfBounds);
        }
        let (ox, oy) = self.offset();
        let (x0, x1, y0, y1) = (x0 + ox, x1 + ox, y0 + oy, y1 + oy);
        self.command(
            cmd::CASET,
            &[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8],
        )?;
        self.command(
            cmd::RASET,
            &[(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8],
        )?;
        self.command(cmd::RAMWR, &[])?;
        self.dc.set_high().map_err(Error::Pin)
    }

    /// Stream RGB565 pixels into the current window.
    pub fn write_pixels<I: IntoIterator<Item = u16>>(&mut self, pixels: I) -> Result<(), SPI, DC> {
        let mut buf = [0u8; CHUNK_PIXELS * 2];
        let mut n = 0;
        for p in pixels {
            buf[n..n + 2].copy_from_slice(&p.to_be_bytes());
            n += 2;
            if n == buf.len() {
                self.spi.write(&buf).map_err(Error::Spi)?;
                n = 0;
            }
        }
        if n > 0 {
            self.spi.write(&buf[..n]).map_err(Error::Spi)?;
        }
        Ok(())
    }

    /// Write pre-formatted big-endian RGB565 bytes into the current window.
    /// The fastest path: hand it a whole line or frame buffer (or use it from
    /// a DMA-capable `SpiDevice`).
    pub fn write_raw(&mut self, bytes: &[u8]) -> Result<(), SPI, DC> {
        self.spi.write(bytes).map_err(Error::Spi)
    }

    /// Fill a rectangle with one RGB565 colour.
    pub fn fill_rect(&mut self, x: u16, y: u16, w: u16, h: u16, color: u16) -> Result<(), SPI, DC> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        self.set_window(x, y, x + w - 1, y + h - 1)?;
        let [hi, lo] = color.to_be_bytes();
        let mut buf = [0u8; CHUNK_PIXELS * 2];
        for pair in buf.chunks_exact_mut(2) {
            pair[0] = hi;
            pair[1] = lo;
        }
        let mut remaining = w as u32 * h as u32;
        while remaining > 0 {
            let n = remaining.min(CHUNK_PIXELS as u32);
            self.spi.write(&buf[..n as usize * 2]).map_err(Error::Spi)?;
            remaining -= n;
        }
        Ok(())
    }

    /// Fill the whole screen with one RGB565 colour.
    pub fn fill_screen(&mut self, color: u16) -> Result<(), SPI, DC> {
        let (w, h) = (self.width(), self.height());
        self.fill_rect(0, 0, w, h, color)
    }

    /// Set one pixel. Slow (a full window setup per pixel); prefer
    /// rectangles or streaming for anything sizeable.
    pub fn set_pixel(&mut self, x: u16, y: u16, color: u16) -> Result<(), SPI, DC> {
        self.set_window(x, y, x, y)?;
        self.spi.write(&color.to_be_bytes()).map_err(Error::Spi)
    }

    /// Display off and sleep in (low power; contents are kept).
    pub fn sleep(&mut self, delay: &mut impl DelayNs) -> Result<(), SPI, DC> {
        self.command(cmd::DISPOFF, &[])?;
        self.command(cmd::SLPIN, &[])?;
        delay.delay_ms(5);
        Ok(())
    }

    /// Leave sleep and turn the display back on.
    pub fn wake(&mut self, delay: &mut impl DelayNs) -> Result<(), SPI, DC> {
        self.command(cmd::SLPOUT, &[])?;
        delay.delay_ms(120);
        self.command(cmd::DISPON, &[])
    }

    /// Turn the display output on or off without sleeping the controller.
    pub fn set_display_on(&mut self, on: bool) -> Result<(), SPI, DC> {
        self.command(if on { cmd::DISPON } else { cmd::DISPOFF }, &[])
    }

    /// Enable (V-blank) or disable the tearing-effect output pin.
    pub fn set_tearing_effect(&mut self, enabled: bool) -> Result<(), SPI, DC> {
        if enabled {
            self.command(cmd::TEON, &[0x00])
        } else {
            self.command(cmd::TEOFF, &[])
        }
    }
}

/// Marker type for "no reset pin": use `None::<NoResetPin>` as the `rst`
/// argument when the panel's RES line is tied high or to the MCU reset.
pub struct NoResetPin;

impl embedded_hal::digital::ErrorType for NoResetPin {
    type Error = core::convert::Infallible;
}

impl OutputPin for NoResetPin {
    fn set_low(&mut self) -> core::result::Result<(), Self::Error> {
        Ok(())
    }
    fn set_high(&mut self) -> core::result::Result<(), Self::Error> {
        Ok(())
    }
}
