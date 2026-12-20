//! Bus-level tests: a recording SPI device + D/C pin check exactly what the
//! driver sends.
use std::cell::RefCell;
use std::rc::Rc;

use embedded_hal::delay::DelayNs;
use embedded_hal::digital::{ErrorType as PinErrorType, OutputPin};
use embedded_hal::spi::{ErrorType, Operation, SpiDevice};
use jd9853::{Config, Jd9853, NoResetPin, Orientation};

/// One bus event: command byte, or data bytes.
#[derive(Debug, Clone, PartialEq)]
enum Ev {
    Cmd(u8),
    Data(Vec<u8>),
}

#[derive(Default)]
struct Bus {
    dc_high: bool,
    events: Vec<Ev>,
    reset_edges: Vec<bool>,
}

type Shared = Rc<RefCell<Bus>>;

struct Spi(Shared);
impl ErrorType for Spi {
    type Error = core::convert::Infallible;
}
impl SpiDevice for Spi {
    fn transaction(&mut self, ops: &mut [Operation<'_, u8>]) -> Result<(), Self::Error> {
        let mut b = self.0.borrow_mut();
        for op in ops {
            if let Operation::Write(w) = op {
                if b.dc_high {
                    // merge consecutive data writes
                    if let Some(Ev::Data(d)) = b.events.last_mut() {
                        d.extend_from_slice(w);
                        continue;
                    }
                    b.events.push(Ev::Data(w.to_vec()));
                } else {
                    assert_eq!(w.len(), 1, "commands are single bytes");
                    b.events.push(Ev::Cmd(w[0]));
                }
            }
        }
        Ok(())
    }
}

struct Dc(Shared);
impl PinErrorType for Dc {
    type Error = core::convert::Infallible;
}
impl OutputPin for Dc {
    fn set_low(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().dc_high = false;
        Ok(())
    }
    fn set_high(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().dc_high = true;
        Ok(())
    }
}

struct Rst(Shared);
impl PinErrorType for Rst {
    type Error = core::convert::Infallible;
}
impl OutputPin for Rst {
    fn set_low(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().reset_edges.push(false);
        Ok(())
    }
    fn set_high(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().reset_edges.push(true);
        Ok(())
    }
}

#[derive(Default)]
struct Delay(u64);
impl DelayNs for Delay {
    fn delay_ns(&mut self, ns: u32) {
        self.0 += ns as u64;
    }
}

fn display(config: Config) -> (Jd9853<Spi, Dc, Rst>, Shared) {
    let bus: Shared = Rc::default();
    let d = Jd9853::new(
        Spi(bus.clone()),
        Dc(bus.clone()),
        Some(Rst(bus.clone())),
        config,
    );
    (d, bus)
}

fn take(bus: &Shared) -> Vec<Ev> {
    std::mem::take(&mut bus.borrow_mut().events)
}

#[test]
fn init_minimal_sequence() {
    let (mut d, bus) = display(Config::default().orientation(Orientation::LandscapeFlipped));
    let mut delay = Delay::default();
    d.init(&mut delay).unwrap();
    let ev = take(&bus);
    assert_eq!(bus.borrow().reset_edges, vec![true, false, true]);
    // reset, sleep out, RGB565, MADCTL (MV|MX|MY|BGR), inversion off
    assert_eq!(
        &ev[..6],
        &[
            Ev::Cmd(0x01),
            Ev::Cmd(0x11),
            Ev::Cmd(0x3A),
            Ev::Data(vec![0x05]),
            Ev::Cmd(0x36),
            Ev::Data(vec![0xE8]),
        ]
    );
    assert_eq!(ev[6], Ev::Cmd(0x20));
    // clear: window covers 296x240 shifted 24 columns into GRAM
    assert_eq!(ev[7], Ev::Cmd(0x2A));
    assert_eq!(ev[8], Ev::Data(vec![0, 24, 0x01, 0x3F])); // 24..319
    assert_eq!(ev[9], Ev::Cmd(0x2B));
    assert_eq!(ev[10], Ev::Data(vec![0, 0, 0, 239]));
    assert_eq!(ev[11], Ev::Cmd(0x2C));
    match &ev[12] {
        Ev::Data(px) => {
            assert_eq!(px.len(), 296 * 240 * 2);
            assert!(px.iter().all(|&b| b == 0));
        }
        e => panic!("expected pixel data, got {e:?}"),
    }
    assert_eq!(ev[13], Ev::Cmd(0x29));
    assert_eq!(ev.len(), 14);
    // reset pulses + SWRESET + SLPOUT + DISPON waits
    assert!(delay.0 >= 400_000_000);
}

#[test]
fn dimensions_follow_orientation() {
    let (d, _) = display(Config::default());
    assert_eq!((d.width(), d.height()), (240, 296));
    let (d, _) = display(Config::default().orientation(Orientation::Landscape));
    assert_eq!((d.width(), d.height()), (296, 240));
}

#[test]
fn window_offsets() {
    let (mut d, bus) = display(Config::default().orientation(Orientation::Landscape));
    d.set_window(10, 20, 11, 21).unwrap();
    assert_eq!(
        take(&bus),
        vec![
            Ev::Cmd(0x2A),
            Ev::Data(vec![0, 10, 0, 11]),
            Ev::Cmd(0x2B),
            Ev::Data(vec![0, 20, 0, 21]),
            Ev::Cmd(0x2C)
        ]
    );
    d.set_orientation(Orientation::PortraitFlipped).unwrap();
    take(&bus);
    d.set_window(0, 0, 239, 295).unwrap();
    let ev = take(&bus);
    assert_eq!(ev[1], Ev::Data(vec![0, 0, 0, 239]));
    assert_eq!(ev[3], Ev::Data(vec![0, 24, 0x01, 0x3F]));
    d.set_offset(1, 2);
    d.set_window(0, 0, 0, 0).unwrap();
    let ev = take(&bus);
    assert_eq!(ev[1], Ev::Data(vec![0, 1, 0, 1]));
    assert_eq!(ev[3], Ev::Data(vec![0, 2, 0, 2]));
}

#[test]
fn out_of_bounds_rejected() {
    let (mut d, bus) = display(Config::default());
    assert!(d.set_window(0, 0, 240, 10).is_err());
    assert!(d.set_window(5, 0, 4, 10).is_err());
    assert!(take(&bus).is_empty());
}

#[test]
fn fill_rect_pixels_big_endian() {
    let (mut d, bus) = display(Config::default());
    d.fill_rect(1, 1, 100, 3, 0xF81F).unwrap();
    let ev = take(&bus);
    match ev.last().unwrap() {
        Ev::Data(px) => {
            assert_eq!(px.len(), 300 * 2);
            assert!(px.chunks(2).all(|c| c == [0xF8, 0x1F]));
        }
        e => panic!("{e:?}"),
    }
}

#[test]
fn madctl_override_and_rgb() {
    let (mut d, bus) = display(Config::default().bgr(false).invert(true).madctl(0x60));
    d.init(&mut Delay::default()).unwrap();
    let ev = take(&bus);
    // override used as-is, no BGR bit, inversion on
    assert_eq!(
        ev[4..7],
        [Ev::Cmd(0x36), Ev::Data(vec![0x60]), Ev::Cmd(0x21)]
    );
    // set_orientation drops the override
    d.set_orientation(Orientation::Landscape).unwrap();
    assert_eq!(take(&bus)[0..2], [Ev::Cmd(0x36), Ev::Data(vec![0x20])]);
}

#[test]
fn no_reset_pin() {
    let bus: Shared = Rc::default();
    let mut d = Jd9853::new(
        Spi(bus.clone()),
        Dc(bus.clone()),
        None::<NoResetPin>,
        Config::default(),
    );
    d.init(&mut Delay::default()).unwrap();
    assert!(bus.borrow().reset_edges.is_empty());
    assert_eq!(bus.borrow().events[0], Ev::Cmd(0x01));
}

#[test]
fn sleep_wake() {
    let (mut d, bus) = display(Config::default());
    let mut delay = Delay::default();
    d.sleep(&mut delay).unwrap();
    d.wake(&mut delay).unwrap();
    assert_eq!(
        take(&bus),
        vec![Ev::Cmd(0x28), Ev::Cmd(0x10), Ev::Cmd(0x11), Ev::Cmd(0x29)]
    );
    assert!(delay.0 >= 120_000_000);
}

#[cfg(feature = "graphics")]
mod graphics {
    use super::*;
    use embedded_graphics::pixelcolor::Rgb565;
    use embedded_graphics::prelude::*;
    use embedded_graphics::primitives::{PrimitiveStyle, Rectangle};

    #[test]
    fn draw_rectangle_and_clip() {
        let (mut d, bus) = display(Config::default());
        assert_eq!(d.size(), Size::new(240, 296));
        Rectangle::new(Point::new(230, 290), Size::new(20, 20))
            .into_styled(PrimitiveStyle::with_fill(Rgb565::RED))
            .draw(&mut d)
            .unwrap();
        let ev = take(&bus);
        // clipped to 10x6 at (230, 290)
        assert_eq!(ev[1], Ev::Data(vec![0, 230, 0, 239]));
        assert_eq!(ev[3], Ev::Data(vec![0x01, 0x22, 0x01, 0x27]));
        match ev.last().unwrap() {
            Ev::Data(px) => {
                assert_eq!(px.len(), 60 * 2);
                assert!(px.chunks(2).all(|c| c == [0xF8, 0x00]));
            }
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn fill_contiguous_partial() {
        let (mut d, bus) = display(Config::default());
        let area = Rectangle::new(Point::new(-1, 0), Size::new(3, 1));
        let colors = [Rgb565::RED, Rgb565::GREEN, Rgb565::BLUE];
        d.fill_contiguous(&area, colors).unwrap();
        let ev = take(&bus);
        assert_eq!(ev[1], Ev::Data(vec![0, 0, 0, 1]));
        assert_eq!(ev.last().unwrap(), &Ev::Data(vec![0x07, 0xE0, 0x00, 0x1F]));
    }

    #[test]
    fn pixels_outside_ignored() {
        let (mut d, bus) = display(Config::default());
        Pixel(Point::new(-5, 3), Rgb565::WHITE)
            .draw(&mut d)
            .unwrap();
        Pixel(Point::new(3, 3), Rgb565::WHITE).draw(&mut d).unwrap();
        let ev = take(&bus);
        assert_eq!(ev.len(), 6);
        assert_eq!(ev[5], Ev::Data(vec![0xFF, 0xFF]));
    }
}
