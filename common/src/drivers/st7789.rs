use core::sync::atomic::{AtomicU32, Ordering};
use embassy_futures::yield_now;
use embassy_sync::mutex::Mutex;
use crate::PlatformMutex;
use embassy_time::{Instant, Timer};
use embedded_hal::digital::OutputPin;
use embedded_hal_async::spi::SpiBus;

static SPI_BUS_WAITERS: AtomicU32 = AtomicU32::new(0);

pub const DISPLAY_WIDTH: u16 = 240;
pub const DISPLAY_HEIGHT: u16 = 135;

const CMD_SWRESET: u8 = 0x01;
const CMD_SLPOUT: u8 = 0x11;
const CMD_NORON: u8 = 0x13;
const CMD_INVON: u8 = 0x21;
const CMD_DISPON: u8 = 0x29;
const CMD_CASET: u8 = 0x2A;
const CMD_RASET: u8 = 0x2B;
const CMD_RAMWR: u8 = 0x2C;
const CMD_MADCTL: u8 = 0x36;
const CMD_COLMOD: u8 = 0x3A;
const CMD_PORCTRL: u8 = 0xB2;
const CMD_GCTRL: u8 = 0xB7;
const CMD_VCOMS: u8 = 0xBB;
const CMD_LCMCTRL: u8 = 0xC0;
const CMD_VDVVRHEN: u8 = 0xC2;
const CMD_VRHS: u8 = 0xC3;
const CMD_VDVSET: u8 = 0xC4;
const CMD_FRCTR2: u8 = 0xC6;
const CMD_PWCTRL1: u8 = 0xD0;
const CMD_PVGAMCTRL: u8 = 0xE0;
const CMD_NVGAMCTRL: u8 = 0xE1;

const MADCTL_MX: u8 = 0x40;
const MADCTL_MY: u8 = 0x80;
const MADCTL_MV: u8 = 0x20;
const MADCTL_RGB: u8 = 0x00;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rotation {
    Portrait0,
    Landscape90,
    Portrait180,
    Landscape270,
}

impl Rotation {
    fn madctl(self) -> u8 {
        match self {
            Rotation::Portrait0 => MADCTL_MX | MADCTL_MY | MADCTL_RGB,
            Rotation::Landscape90 => MADCTL_MV | MADCTL_MY | MADCTL_RGB,
            Rotation::Portrait180 => MADCTL_RGB,
            Rotation::Landscape270 => MADCTL_MV | MADCTL_MX | MADCTL_RGB,
        }
    }

    fn offsets(self) -> (u16, u16) {
        match self {
            Rotation::Portrait0 => (52, 40),
            Rotation::Landscape90 => (40, 52),
            Rotation::Portrait180 => (53, 40),
            Rotation::Landscape270 => (40, 53),
        }
    }

    pub fn width(self) -> u16 {
        match self {
            Rotation::Portrait0 | Rotation::Portrait180 => DISPLAY_HEIGHT,
            Rotation::Landscape90 | Rotation::Landscape270 => DISPLAY_WIDTH,
        }
    }

    pub fn height(self) -> u16 {
        match self {
            Rotation::Portrait0 | Rotation::Portrait180 => DISPLAY_WIDTH,
            Rotation::Landscape90 | Rotation::Landscape270 => DISPLAY_HEIGHT,
        }
    }
}

#[derive(Debug)]
pub enum Error {
    Spi,
    Gpio,
}

struct CsGuard<'a, CS: OutputPin> {
    cs: &'a mut CS,
}

impl<'a, CS: OutputPin> CsGuard<'a, CS> {
    fn assert(cs: &'a mut CS) -> Result<Self, Error> {
        cs.set_low().map_err(|_| Error::Gpio)?;
        Ok(Self { cs })
    }
}

impl<'a, CS: OutputPin> Drop for CsGuard<'a, CS> {
    fn drop(&mut self) {
        let _ = self.cs.set_high();
    }
}

#[derive(Clone, Copy)]
pub struct WindowWrite<'a> {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub pixels: &'a [u8],
    pub stride_bytes: usize,
}

impl<'a> WindowWrite<'a> {
    pub const EMPTY: Self = Self {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        pixels: &[],
        stride_bytes: 0,
    };
}

pub struct ST7789<SPI, DC, CS>
where
    SPI: SpiBus + 'static,
    DC: OutputPin + 'static,
    CS: OutputPin + 'static,
{
    spi: &'static Mutex<PlatformMutex, SPI>,
    dc: &'static Mutex<PlatformMutex, DC>,
    cs: CS,
    rotation: Rotation,
    col_offset: u16,
    row_offset: u16,
    sleep: bool,
    spi_wait_us: AtomicU32,
}

impl<SPI, DC, CS> ST7789<SPI, DC, CS>
where
    SPI: SpiBus + 'static,
    DC: OutputPin + 'static,
    CS: OutputPin + 'static,
{
    pub fn new(
        spi: &'static Mutex<PlatformMutex, SPI>,
        dc: &'static Mutex<PlatformMutex, DC>,
        cs: CS,
        rotation: Rotation,
    ) -> Self {
        let (col_offset, row_offset) = rotation.offsets();
        Self {
            spi,
            dc,
            cs,
            rotation,
            col_offset,
            row_offset,
            sleep: false,
            spi_wait_us: AtomicU32::new(0),
        }
    }

    pub fn reset_spi_wait_us(&self) {
        self.spi_wait_us.store(0, Ordering::Relaxed);
    }

    pub fn take_spi_wait_us(&self) -> u32 {
        self.spi_wait_us.swap(0, Ordering::Relaxed)
    }

    async fn lock_bus(
        spi: &'static Mutex<PlatformMutex, SPI>,
        wait_us: &AtomicU32,
    ) -> embassy_sync::mutex::MutexGuard<'static, PlatformMutex, SPI> {
        SPI_BUS_WAITERS.fetch_add(1, Ordering::SeqCst);
        if SPI_BUS_WAITERS.load(Ordering::SeqCst) > 1 {
            yield_now().await;
        }
        let started = Instant::now();
        let guard = spi.lock().await;
        SPI_BUS_WAITERS.fetch_sub(1, Ordering::SeqCst);
        wait_us.fetch_add(started.elapsed().as_micros() as u32, Ordering::Relaxed);
        guard
    }

    pub async fn init(&mut self) -> Result<(), Error> {
        self.send_command(CMD_SWRESET).await?;
        Timer::after_millis(150).await;

        self.send_command(CMD_SLPOUT).await?;
        Timer::after_millis(150).await;

        self.send_command(CMD_COLMOD).await?;
        self.send_data(&[0x55]).await?;

        self.send_command(CMD_MADCTL).await?;
        self.send_data(&[self.rotation.madctl()]).await?;

        self.send_command(CMD_PORCTRL).await?;
        self.send_data(&[0x0C, 0x0C, 0x00, 0x33, 0x33]).await?;

        self.send_command(CMD_GCTRL).await?;
        self.send_data(&[0x35]).await?;

        self.send_command(CMD_VCOMS).await?;
        self.send_data(&[0x28]).await?;

        self.send_command(CMD_LCMCTRL).await?;
        self.send_data(&[0x0C]).await?;

        self.send_command(CMD_VDVVRHEN).await?;
        self.send_data(&[0x01]).await?;

        self.send_command(CMD_VRHS).await?;
        self.send_data(&[0x10]).await?;

        self.send_command(CMD_VDVSET).await?;
        self.send_data(&[0x20]).await?;

        self.send_command(CMD_FRCTR2).await?;
        self.send_data(&[0x0F]).await?;

        self.send_command(CMD_PWCTRL1).await?;
        self.send_data(&[0xA4, 0xA1]).await?;

        self.send_command(CMD_PVGAMCTRL).await?;
        self.send_data(&[
            0xD0, 0x00, 0x02, 0x07, 0x0A, 0x28, 0x32, 0x44, 0x42, 0x06, 0x0E, 0x12, 0x14, 0x17,
        ])
        .await?;

        self.send_command(CMD_NVGAMCTRL).await?;
        self.send_data(&[
            0xD0, 0x00, 0x02, 0x07, 0x0A, 0x28, 0x31, 0x54, 0x47, 0x0E, 0x1C, 0x17, 0x1B, 0x1E,
        ])
        .await?;

        self.send_command(CMD_INVON).await?;
        self.send_command(CMD_NORON).await?;
        self.send_command(CMD_DISPON).await?;
        Timer::after_millis(120).await;

        Ok(())
    }

    pub async fn sleep(&mut self) -> Result<(), Error> {
        let mut spi = Self::lock_bus(self.spi, &self.spi_wait_us).await;
        let mut dc = self.dc.lock().await;
        self.sleep = true;
        self.cs.set_low().map_err(|_| Error::Gpio)?;
        dc.set_low().map_err(|_| Error::Gpio)?;
        // MOSI keeps the last bit shifted out; clock one zero byte (a NOP for
        // the ST7789) so SCK and MOSI rest low while the display rail is off.
        spi.write(&[0u8]).await.map_err(|_| Error::Spi)
    }

    pub async fn wake(&mut self) -> Result<(), Error> {
        self.cs.set_high().map_err(|_| Error::Gpio)?;
        self.sleep = false;
        Ok(())
    }

    pub async fn set_window(&mut self, x: u16, y: u16, w: u16, h: u16) -> Result<(), Error> {
        if self.sleep {
            return Ok(());
        }
        let col_offset = self.col_offset;
        let row_offset = self.row_offset;
        let mut spi = Self::lock_bus(self.spi, &self.spi_wait_us).await;
        let mut dc = self.dc.lock().await;
        let _cs = CsGuard::assert(&mut self.cs)?;
        Self::write_window_header(&mut *spi, &mut *dc, col_offset, row_offset, x, y, w, h).await
    }

    pub async fn write_window(&mut self, x: u16, y: u16, w: u16, h: u16, data: &[u8]) -> Result<(), Error> {
        self.write_windows(&[WindowWrite {
            x,
            y,
            w,
            h,
            pixels: data,
            stride_bytes: w as usize * 2,
        }])
        .await
    }

    pub async fn write_window_rows(
        &mut self,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        pixels: &[u8],
        stride_bytes: usize,
    ) -> Result<(), Error> {
        self.write_windows(&[WindowWrite {
            x,
            y,
            w,
            h,
            pixels,
            stride_bytes,
        }])
        .await
    }

    pub async fn write_windows(&mut self, windows: &[WindowWrite<'_>]) -> Result<(), Error> {
        if self.sleep {
            return Ok(());
        }
        if windows.is_empty() {
            return Ok(());
        }
        let col_offset = self.col_offset;
        let row_offset = self.row_offset;
        let mut spi = Self::lock_bus(self.spi, &self.spi_wait_us).await;
        let mut dc = self.dc.lock().await;
        for win in windows {
            let row_bytes = win.w as usize * 2;
            if row_bytes == 0 || win.h == 0 {
                continue;
            }
            let _cs = CsGuard::assert(&mut self.cs)?;
            Self::write_window_header(
                &mut *spi,
                &mut *dc,
                col_offset,
                row_offset,
                win.x,
                win.y,
                win.w,
                win.h,
            )
            .await?;
            dc.set_high().map_err(|_| Error::Gpio)?;
            if win.stride_bytes == row_bytes {
                let len = row_bytes * win.h as usize;
                spi.write(&win.pixels[..len])
                    .await
                    .map_err(|_| Error::Spi)?;
            } else {
                for row in 0..win.h as usize {
                    let start = row * win.stride_bytes;
                    let end = start + row_bytes;
                    spi.write(&win.pixels[start..end])
                        .await
                        .map_err(|_| Error::Spi)?;
                }
            }
        }
        Ok(())
    }

    pub async fn draw(&mut self, framebuffer: &[u8]) -> Result<(), Error> {
        let w = self.rotation.width();
        let h = self.rotation.height();
        self.write_window(0, 0, w, h, framebuffer).await
    }

    pub async fn fill_color(&mut self, color: u16) -> Result<(), Error> {
        let w = self.rotation.width();
        let h = self.rotation.height();

        let hi = (color >> 8) as u8;
        let lo = color as u8;
        const CHUNK_PIXELS: usize = 240;
        let mut chunk = [0u8; CHUNK_PIXELS * 2];
        for i in 0..CHUNK_PIXELS {
            chunk[i * 2] = hi;
            chunk[i * 2 + 1] = lo;
        }

        if self.sleep {
            return Ok(());
        }
        let col_offset = self.col_offset;
        let row_offset = self.row_offset;
        let mut spi = Self::lock_bus(self.spi, &self.spi_wait_us).await;
        let mut dc = self.dc.lock().await;
        let _cs = CsGuard::assert(&mut self.cs)?;
        Self::write_window_header(&mut *spi, &mut *dc, col_offset, row_offset, 0, 0, w, h).await?;
        dc.set_high().map_err(|_| Error::Gpio)?;
        let total_pixels = w as u32 * h as u32;
        let mut remaining = total_pixels;
        while remaining > 0 {
            let count = remaining.min(CHUNK_PIXELS as u32);
            spi.write(&chunk[..count as usize * 2])
                .await
                .map_err(|_| Error::Spi)?;
            remaining -= count;
        }
        Ok(())
    }

    pub async fn set_rotation(&mut self, rotation: Rotation) -> Result<(), Error> {
        self.rotation = rotation;
        let (col_offset, row_offset) = rotation.offsets();
        self.col_offset = col_offset;
        self.row_offset = row_offset;

        self.send_command(CMD_MADCTL).await?;
        self.send_data(&[rotation.madctl()]).await
    }

    async fn write_window_header(
        spi: &mut SPI,
        dc: &mut DC,
        col_offset: u16,
        row_offset: u16,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
    ) -> Result<(), Error> {
        let x0 = x + col_offset;
        let x1 = x + w - 1 + col_offset;
        let y0 = y + row_offset;
        let y1 = y + h - 1 + row_offset;

        dc.set_low().map_err(|_| Error::Gpio)?;
        spi.write(&[CMD_CASET]).await.map_err(|_| Error::Spi)?;
        dc.set_high().map_err(|_| Error::Gpio)?;
        spi.write(&[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8])
            .await
            .map_err(|_| Error::Spi)?;

        dc.set_low().map_err(|_| Error::Gpio)?;
        spi.write(&[CMD_RASET]).await.map_err(|_| Error::Spi)?;
        dc.set_high().map_err(|_| Error::Gpio)?;
        spi.write(&[(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8])
            .await
            .map_err(|_| Error::Spi)?;

        dc.set_low().map_err(|_| Error::Gpio)?;
        spi.write(&[CMD_RAMWR]).await.map_err(|_| Error::Spi)?;
        Ok(())
    }

    async fn send_command(&mut self, cmd: u8) -> Result<(), Error> {
        if self.sleep {
            return Ok(());
        }
        let mut spi = Self::lock_bus(self.spi, &self.spi_wait_us).await;
        let mut dc = self.dc.lock().await;
        let _cs = CsGuard::assert(&mut self.cs)?;
        dc.set_low().map_err(|_| Error::Gpio)?;
        spi.write(&[cmd]).await.map_err(|_| Error::Spi)?;
        Ok(())
    }

    async fn send_data(&mut self, data: &[u8]) -> Result<(), Error> {
        if self.sleep {
            return Ok(());
        }
        let mut spi = Self::lock_bus(self.spi, &self.spi_wait_us).await;
        let mut dc = self.dc.lock().await;
        let _cs = CsGuard::assert(&mut self.cs)?;
        dc.set_high().map_err(|_| Error::Gpio)?;
        spi.write(data).await.map_err(|_| Error::Spi)?;
        Ok(())
    }
}
