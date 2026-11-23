//! Rasterise one page of an embedded PDF with the platform PDF engine
//! (Windows.Data.Pdf on Windows, CoreGraphics on macOS).
//! The bytes stay in the note; this only produces a bitmap for the exported PDF.

#[cfg(windows)]
pub use win::render_pdf_page;
#[cfg(target_os = "macos")]
pub use mac::render_pdf_page;

#[cfg(not(any(windows, target_os = "macos")))]
pub fn render_pdf_page(_bytes: &[u8], _page_1based: u32, _dest_w: u32) -> anyhow::Result<Vec<u8>> {
    anyhow::bail!("PDF pages can't be rendered on this platform yet")
}

#[cfg(windows)]
mod win {
    use anyhow::{Context, Result};
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

    /// Bitmap of a 1-based page, `dest_w` pixels wide. Windows writes a PNG.
    pub fn render_pdf_page(bytes: &[u8], page_1based: u32, dest_w: u32) -> Result<Vec<u8>> {
        let dest_w = dest_w.max(1);
        let input = InMemoryRandomAccessStream::new().context("pdf input stream")?;
        let writer = DataWriter::CreateDataWriter(&input).context("pdf writer")?;
        writer.WriteBytes(bytes).context("write pdf bytes")?;
        writer.StoreAsync().context("store pdf")?.join().context("store pdf")?;
        writer.FlushAsync().context("flush pdf")?.join().context("flush pdf")?;
        writer.DetachStream().context("detach pdf stream")?;
        input.Seek(0).context("rewind pdf")?;

        let doc = PdfDocument::LoadFromStreamAsync(&input)
            .context("load pdf")?
            .join()
            .context("load pdf")?;
        let count = doc.PageCount().context("page count")?;
        let index = page_1based.saturating_sub(1);
        if index >= count {
            anyhow::bail!("pdf has no page {page_1based}");
        }
        let page = doc.GetPage(index).context("get page")?;
        let size = page.Size().context("page size")?;
        let dest_h = ((dest_w as f32) * size.Height / size.Width.max(1.0))
            .round()
            .max(1.0) as u32;

        let opts = PdfPageRenderOptions::new().context("render options")?;
        opts.SetDestinationWidth(dest_w).context("dest width")?;
        opts.SetDestinationHeight(dest_h).context("dest height")?;

        let output = InMemoryRandomAccessStream::new().context("pdf output stream")?;
        page.RenderWithOptionsToStreamAsync(&output, &opts)
            .context("render page")?
            .join()
            .context("render page")?;
        output.Seek(0).context("rewind render")?;
        let len = output.Size().context("render size")? as u32;
        if len == 0 {
            anyhow::bail!("pdf page rendered empty");
        }
        let reader = DataReader::CreateDataReader(&output).context("read render")?;
        reader.LoadAsync(len).context("load render")?.join().context("load render")?;
        let mut buf = vec![0u8; len as usize];
        reader.ReadBytes(&mut buf).context("copy render")?;
        Ok(buf)
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use anyhow::{Context, Result};
    use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGBitmapContextGetData, CGColorSpace, CGContext, CGDataProvider,
        CGImageAlphaInfo, CGPDFBox, CGPDFDocument, CGPDFPage,
    };

    /// PNG of a 1-based page, `dest_w` pixels wide, on white, like the Windows engine.
    pub fn render_pdf_page(bytes: &[u8], page_1based: u32, dest_w: u32) -> Result<Vec<u8>> {
        let dest_w = dest_w.max(1);
        let data = CFData::from_bytes(bytes);
        let provider = CGDataProvider::with_cf_data(Some(&data)).context("pdf data provider")?;
        let doc = CGPDFDocument::with_provider(Some(&provider)).context("load pdf")?;
        let count = CGPDFDocument::number_of_pages(Some(&doc));
        if page_1based == 0 || page_1based as usize > count {
            anyhow::bail!("pdf has no page {page_1based}");
        }
        let page = CGPDFDocument::page(Some(&doc), page_1based as usize).context("get page")?;

        // The crop box is what viewers show; CoreGraphics falls back to the media box.
        let crop = CGPDFPage::box_rect(Some(&page), CGPDFBox::CropBox);
        let rotation = CGPDFPage::rotation_angle(Some(&page)).rem_euclid(360);
        let (pw, ph) = if rotation == 90 || rotation == 270 {
            (crop.size.height, crop.size.width)
        } else {
            (crop.size.width, crop.size.height)
        };
        if pw <= 0.0 || ph <= 0.0 {
            anyhow::bail!("pdf page has no size");
        }
        let dest_h = ((dest_w as f64) * ph / pw).round().max(1.0) as u32;
        let (w, h) = (dest_w as usize, dest_h as usize);
        if w.saturating_mul(h) > 200_000_000 {
            anyhow::bail!("pdf page render too large");
        }

        let space = CGColorSpace::new_device_rgb().context("color space")?;
        // SAFETY: a null data pointer makes CoreGraphics own the pixel buffer.
        let ctx = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                w,
                h,
                8,
                w * 4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .context("bitmap context")?;

        let full = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64));
        CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 1.0, 1.0, 1.0);
        CGContext::fill_rect(Some(&ctx), full);
        // The drawing transform never scales up, so map the page at 1:1 into a
        // point-sized rect (it handles rotation and the crop origin), then scale.
        let transform = CGPDFPage::drawing_transform(
            Some(&page),
            CGPDFBox::CropBox,
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(pw, ph)),
            0,
            true,
        );
        let scale = w as f64 / pw;
        CGContext::scale_ctm(Some(&ctx), scale, scale);
        CGContext::concat_ctm(Some(&ctx), transform);
        CGContext::draw_pdf_page(Some(&ctx), Some(&page));

        let ptr = CGBitmapContextGetData(Some(&ctx)) as *const u8;
        if ptr.is_null() {
            anyhow::bail!("pdf page rendered empty");
        }
        // SAFETY: the context owns w*h*4 bytes and outlives this copy.
        // The background is opaque white, so premultiplied RGBA equals straight RGBA.
        let rgba = unsafe { std::slice::from_raw_parts(ptr, w * h * 4) }.to_vec();
        let img = image::RgbaImage::from_raw(dest_w, dest_h, rgba).context("pdf bitmap")?;
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .context("encode png")?;
        Ok(png)
    }
}
