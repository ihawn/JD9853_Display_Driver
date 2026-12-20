# jd9853

`no_std` Rust driver for the **JD9853** TFT display controller, built on
[`embedded-hal`](https://docs.rs/embedded-hal/1) 1.0, with optional
[`embedded-graphics`](https://docs.rs/embedded-graphics) support.

The JD9853 drives small IPS modules such as the 2.01" 240x296 panel (also
1.47" and 1.83" variants). This driver was extracted from the
[HuzBoy](https://github.com/ihawn/HuzBoy) handheld firmware, where it runs a
2.01" 240x296 module from an RP2350 at ~42 MHz SPI.

## Features

- Any MCU with an `embedded-hal` 1.0 `SpiDevice` and two output pins (D/C, optional reset)
- RGB565, four orientations, BGR/RGB, colour inversion, GRAM offsets handled for you
- Fast paths: `fill_rect`, `write_pixels` (iterator), `write_raw` (pre-formatted big-endian buffer, for DMA or frame buffers)
- `embedded-graphics` `DrawTarget<Color = Rgb565>` with clipping (default `graphics` feature)
- Sleep / wake, display on/off, tearing-effect output
- Three init sequences: `Minimal` (default, uses the panel's factory settings), and two vendor tables

## Usage

```toml
[dependencies]
jd9853 = { git = "https://github.com/ihawn/JD9853_Display_Driver" }
```

```rust
use jd9853::{Config, Jd9853, Orientation};

// spi: impl SpiDevice (owns CS), dc / rst: impl OutputPin, delay: impl DelayNs
let config = Config::default().orientation(Orientation::Landscape);
let mut display = Jd9853::new(spi, dc, Some(rst), config);
display.init(&mut delay)?;

display.fill_screen(0x0000)?;                // RGB565 black
display.fill_rect(10, 10, 100, 40, 0xF800)?; // red

// stream a block of pixels
display.set_window(0, 0, 15, 15)?;
display.write_pixels((0..256).map(|i| i as u16 * 0x0841))?;

// or use embedded-graphics
use embedded_graphics::{pixelcolor::Rgb565, prelude::*, primitives::*};
Circle::new(Point::new(120, 80), 60)
    .into_styled(PrimitiveStyle::with_fill(Rgb565::GREEN))
    .draw(&mut display)?;
```

No reset pin wired? Pass `None::<jd9853::NoResetPin>`.

A complete Raspberry Pi Pico 2 (RP2350) example using `rp235x-hal` is in
[`examples/rp2350`](examples/rp2350): `cargo run --release --bin demo` (colour bars + text, HuzBoy wiring) or `--bin flash_colors` (cycling full-screen colours with orientation markers, breadboard wiring DC GP7 / CS GP8, 1 MHz with slow edges; USB serial logs each step and `b` reboots it into BOOTSEL for reflashing).

## Wiring

| Panel pin | Connect to |
|---|---|
| VCC | 3.3 V |
| GND | GND |
| SCL | SPI SCK |
| SDA | SPI MOSI (the panel is write-only, no MISO) |
| CS | chip select (managed by your `SpiDevice`) |
| DC | any GPIO |
| RES | any GPIO, or tie high and use `NoResetPin` |
| BL | backlight: 3.3 V, or a GPIO/PWM (not controlled by this driver) |

SPI mode 0. The HuzBoy (short soldered wires) runs it at 41.7 MHz.

**Breadboards / long jumper wires:** ringing on SCK can double-clock the panel, which
shows up as a lit backlight with no image. Use slow pin slew rate, 2 mA drive and a
low clock (1 MHz is known good), as the `flash_colors` example does:

```rust
sck.set_slew_rate(OutputSlewRate::Slow);
sck.set_drive_strength(OutputDriveStrength::TwoMilliAmps);
// same for MOSI, DC, CS, RES; then init the SPI bus at 1.MHz()
```

## Panel notes (2.01" 240x296 module)

- **Init:** the vendor init tables (`Waveshare147`, `Boe183`) made the Estardyn 2.01"
  module ignore pixel writes; `InitSequence::Minimal` (sleep out + RGB565) works. Try
  the others if your panel shows nothing with `Minimal`.
- **Colours:** BGR order, inversion off (the `Config` defaults).
- **Orientation:** this module scans mirrored compared to most MIPI panels, so
  unmirrored landscape is MADCTL `MV` alone. `Portrait`, `Landscape` and
  `LandscapeFlipped` are verified on hardware; `PortraitFlipped` is derived from them.
  If your image comes out mirrored, override with `Config::madctl(..)`.
- **Offsets:** the 296 visible rows sit in a 320-row frame memory, so flipped
  orientations start 24 lines in. That's applied automatically; override with
  `Config::offset(x, y)` if your panel differs.

## Testing

`cargo test` runs bus-level tests against a recording SPI device (exact command
and pixel bytes). The crate also builds for `thumbv6m-none-eabi` and
`thumbv8m.main-none-eabihf`.

## License

MIT or Apache-2.0, at your option.
