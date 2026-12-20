//! embedded-graphics support (`graphics` feature).

use embedded_graphics_core::draw_target::DrawTarget;
use embedded_graphics_core::geometry::{Dimensions, OriginDimensions, Size};
use embedded_graphics_core::pixelcolor::raw::{RawData, RawU16};
use embedded_graphics_core::pixelcolor::Rgb565;
use embedded_graphics_core::primitives::{PointsIter, Rectangle};
use embedded_graphics_core::Pixel;
use embedded_hal::digital::OutputPin;
use embedded_hal::spi::SpiDevice;

use crate::{Error, Jd9853};

fn raw(c: Rgb565) -> u16 {
    RawU16::from(c).into_inner()
}

impl<SPI, DC, RST> OriginDimensions for Jd9853<SPI, DC, RST>
where
    SPI: SpiDevice,
    DC: OutputPin,
    RST: OutputPin,
{
    fn size(&self) -> Size {
        Size::new(self.width() as u32, self.height() as u32)
    }
}

impl<SPI, DC, RST> DrawTarget for Jd9853<SPI, DC, RST>
where
    SPI: SpiDevice,
    DC: OutputPin,
    RST: OutputPin,
{
    type Color = Rgb565;
    type Error = Error<SPI::Error, DC::Error>;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        let (w, h) = (self.width() as i32, self.height() as i32);
        for Pixel(p, c) in pixels {
            if p.x >= 0 && p.y >= 0 && p.x < w && p.y < h {
                self.set_pixel(p.x as u16, p.y as u16, raw(c))?;
            }
        }
        Ok(())
    }

    fn fill_contiguous<I>(&mut self, area: &Rectangle, colors: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Self::Color>,
    {
        let clipped = area.intersection(&self.bounding_box());
        if clipped.size.width == 0 || clipped.size.height == 0 {
            return Ok(());
        }
        if clipped == *area {
            let x0 = area.top_left.x as u16;
            let y0 = area.top_left.y as u16;
            self.set_window(
                x0,
                y0,
                x0 + area.size.width as u16 - 1,
                y0 + area.size.height as u16 - 1,
            )?;
            return self.write_pixels(colors.into_iter().map(raw));
        }
        // Partly off-screen: send only the visible pixels.
        let br = clipped.bottom_right().unwrap();
        let (cx0, cy0) = (clipped.top_left.x, clipped.top_left.y);
        self.set_window(cx0 as u16, cy0 as u16, br.x as u16, br.y as u16)?;
        let pts = area.points();
        let visible = pts
            .zip(colors)
            .filter(|(p, _)| clipped.contains(*p))
            .map(|(_, c)| raw(c));
        self.write_pixels(visible)
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        let r = area.intersection(&self.bounding_box());
        if r.size.width == 0 || r.size.height == 0 {
            return Ok(());
        }
        self.fill_rect(
            r.top_left.x as u16,
            r.top_left.y as u16,
            r.size.width as u16,
            r.size.height as u16,
            raw(color),
        )
    }

    fn clear(&mut self, color: Self::Color) -> Result<(), Self::Error> {
        Jd9853::clear(self, raw(color))
    }
}
