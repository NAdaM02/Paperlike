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

/// Checked against CoreGraphics only; the Windows engine has not been run against these yet.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::render_pdf_page;

    /// A PDF whose pages are `(media box, crop box, rotate, content)`, with a correct xref table.
    fn pdf(pages: &[(&str, Option<&str>, u32, &str)]) -> Vec<u8> {
        let mut objs: Vec<String> = Vec::new();
        let n = pages.len();
        // 1: catalog, 2: pages, then per page: page object, content stream.
        objs.push("<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i * 2)).collect();
        objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")));
        for (i, (media, crop, rotate, content)) in pages.iter().enumerate() {
            let crop = crop.map(|c| format!(" /CropBox [{c}]")).unwrap_or_default();
            objs.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [{media}]{crop} /Rotate {rotate} /Contents {} 0 R >>",
                4 + i * 2
            ));
            objs.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
        }
        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, body) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
        }
        let xref = out.len();
        out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1));
        for o in offsets {
            out.push_str(&format!("{o:010} 00000 n \n"));
        }
        out.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1));
        out.into_bytes()
    }

    fn render(bytes: &[u8], page: u32, w: u32) -> image::RgbaImage {
        let png = render_pdf_page(bytes, page, w).expect("render");
        image::load_from_memory(&png).expect("png").to_rgba8()
    }

    fn dark(img: &image::RgbaImage, x: u32, y: u32) -> bool {
        let p = img.get_pixel(x, y);
        p[0] < 60 && p[1] < 60 && p[2] < 60 && p[3] > 200
    }

    fn white(img: &image::RgbaImage, x: u32, y: u32) -> bool {
        let p = img.get_pixel(x, y);
        p[0] > 240 && p[1] > 240 && p[2] > 240 && p[3] > 200
    }

    /// A black square in the top-left corner of a 200×100 pt page (PDF y grows upward).
    const TOP_LEFT: &str = "0 0 0 rg 0 50 50 50 re f";

    #[test]
    fn page_is_upright_at_the_requested_width() {
        let doc = pdf(&[("0 0 200 100", None, 0, TOP_LEFT)]);
        let img = render(&doc, 1, 400);
        assert_eq!(img.dimensions(), (400, 200));
        assert!(dark(&img, 10, 10), "top-left mark missing: the page is flipped");
        assert!(white(&img, 10, 190), "bottom-left should be paper");
        assert!(white(&img, 390, 10), "top-right should be paper");
        assert!(white(&img, 390, 190), "bottom-right should be paper");
        // Sharp edge: the mark ends at x = 100 px (50 pt × 2) within a pixel or two.
        assert!(dark(&img, 97, 50) && white(&img, 103, 50), "mark edge is blurred or misplaced");
    }

    #[test]
    fn rotated_page_turns_clockwise() {
        // /Rotate 90 shows the page turned clockwise: 100 pt wide, 200 pt tall, top-left → top-right.
        let doc = pdf(&[("0 0 200 100", None, 90, TOP_LEFT)]);
        let img = render(&doc, 1, 200);
        assert_eq!(img.dimensions(), (200, 400));
        assert!(dark(&img, 190, 10), "mark should be top-right after a clockwise turn");
        assert!(white(&img, 10, 10) && white(&img, 10, 390) && white(&img, 190, 390));
    }

    #[test]
    fn crop_box_is_what_shows() {
        // Mark spans x 0..100; the crop starts at x 50, so the visible mark is the left third.
        let doc = pdf(&[("0 0 200 100", Some("50 0 200 100"), 0, "0 0 0 rg 0 50 100 50 re f")]);
        let img = render(&doc, 1, 300);
        assert_eq!(img.dimensions(), (300, 200));
        assert!(dark(&img, 10, 10) && dark(&img, 90, 10));
        assert!(white(&img, 110, 10) && white(&img, 10, 190));
    }

    #[test]
    fn picks_the_right_page_and_rejects_missing_ones() {
        let doc = pdf(&[("0 0 200 100", None, 0, ""), ("0 0 200 100", None, 0, TOP_LEFT)]);
        assert!(white(&render(&doc, 1, 200), 5, 5), "page 1 is blank");
        assert!(dark(&render(&doc, 2, 200), 5, 5), "page 2 has the mark");
        assert!(render_pdf_page(&doc, 0, 200).is_err());
        assert!(render_pdf_page(&doc, 3, 200).is_err());
        assert!(render_pdf_page(b"not a pdf", 1, 200).is_err());
    }
}
