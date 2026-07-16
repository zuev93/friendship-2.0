use core::convert::Infallible;
use embedded_graphics_core::{
    draw_target::DrawTarget,
    geometry::{OriginDimensions, Size},
    pixelcolor::{
        raw::{RawData, RawU16},
        Rgb565,
    },
    primitives::Rectangle,
    Pixel,
};

pub const WIDTH: usize = 240;
pub const HEIGHT: usize = 135;
pub const BUFFER_SIZE: usize = WIDTH * HEIGHT * 2;

pub struct BufferedDisplay {
    buffers: &'static mut [[u8; BUFFER_SIZE]; 2],
    back: u8,
}

impl BufferedDisplay {
    pub fn new(buffers: &'static mut [[u8; BUFFER_SIZE]; 2]) -> Self {
        Self { buffers, back: 0 }
    }

    pub fn swap(&mut self) -> &[u8; BUFFER_SIZE] {
        let front = self.back as usize;
        self.back = 1 - self.back;
        &self.buffers[front]
    }

    fn back_buffer_mut(&mut self) -> &mut [u8; BUFFER_SIZE] {
        &mut self.buffers[self.back as usize]
    }

    fn fill_rect_raw(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb565) {
        let x0 = x0.max(0) as usize;
        let y0 = y0.max(0) as usize;
        let x1 = x1.min(WIDTH as i32) as usize;
        let y1 = y1.min(HEIGHT as i32) as usize;
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let raw = RawU16::from(color).into_inner();
        let hi = (raw >> 8) as u8;
        let lo = raw as u8;
        let buf = self.back_buffer_mut();
        let row_bytes = (x1 - x0) * 2;

        for y in y0..y1 {
            let row_start = (y * WIDTH + x0) * 2;
            let row = &mut buf[row_start..row_start + row_bytes];
            let mut i = 0;
            while i + 1 < row.len() {
                row[i] = hi;
                row[i + 1] = lo;
                i += 2;
            }
        }
    }
}

impl OriginDimensions for BufferedDisplay {
    fn size(&self) -> Size {
        Size::new(WIDTH as u32, HEIGHT as u32)
    }
}

impl DrawTarget for BufferedDisplay {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        let buf = self.back_buffer_mut();
        for Pixel(point, color) in pixels {
            let x = point.x;
            let y = point.y;
            if x >= 0 && x < WIDTH as i32 && y >= 0 && y < HEIGHT as i32 {
                let index = (y as usize * WIDTH + x as usize) * 2;
                let raw = RawU16::from(color).into_inner();
                buf[index] = (raw >> 8) as u8;
                buf[index + 1] = raw as u8;
            }
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        if area.size.width == 0 || area.size.height == 0 {
            return Ok(());
        }
        let x0 = area.top_left.x;
        let y0 = area.top_left.y;
        let x1 = x0 + area.size.width as i32;
        let y1 = y0 + area.size.height as i32;
        self.fill_rect_raw(x0, y0, x1, y1, color);
        Ok(())
    }

    fn clear(&mut self, color: Self::Color) -> Result<(), Self::Error> {
        self.fill_rect_raw(0, 0, WIDTH as i32, HEIGHT as i32, color);
        Ok(())
    }
}
