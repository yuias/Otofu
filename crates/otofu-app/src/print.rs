//! Printing a PDF through the operating system.

/// Prints `pdf`. On macOS the print panel opens over the app at 100 %, with
/// the paper preset to the first page's size, and this returns once it is
/// closed. Elsewhere the PDF is written to a new temporary directory as
/// `file_name` and opened in the default PDF viewer, which prints it.
/// `file_name` also titles the macOS print job.
#[cfg(target_os = "macos")]
pub fn print(pdf: &[u8], file_name: &str) -> Result<(), Box<dyn std::error::Error>> {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::NSPrintInfo;
    use objc2_foundation::{NSCopying, NSData, NSString};
    use objc2_pdf_kit::{PDFDisplayBox, PDFDocument, PDFPrintScalingMode};

    // Jobs run in `ui` on the main thread.
    let mtm = MainThreadMarker::new().expect("print runs on the main thread");
    let data = NSData::with_bytes(pdf);
    // SAFETY: `data` is a live NSData; PDFKit answers nil for bytes it cannot read.
    let document = unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &data) }
        .ok_or("the PDF could not be read")?;
    // SAFETY: getters on a live document; page 0 is asked for only once the
    // count says it exists, since PDFKit may raise rather than answer nil for
    // an index out of range.
    if unsafe { document.pageCount() } == 0 {
        return Err("the PDF has no pages".into());
    }
    let page = unsafe { document.pageAtIndex(0) }.ok_or("the PDF has no pages")?;
    // SAFETY: a getter on a live page.
    let media = unsafe { page.boundsForBox(PDFDisplayBox::MediaBox) };

    // A copy, so the app-wide print settings stay as the user left them. It is
    // set up before the operation is made, which copies it.
    let info = NSPrintInfo::sharedPrintInfo().copy();
    info.setPaperSize(media.size);
    info.setTopMargin(0.0);
    info.setBottomMargin(0.0);
    info.setLeftMargin(0.0);
    info.setRightMargin(0.0);
    // SAFETY: `info` is a live NSPrintInfo, and `mtm` proves the main thread.
    let operation = unsafe {
        document.printOperationForPrintInfo_scalingMode_autoRotate(
            Some(&info),
            PDFPrintScalingMode::PageScaleNone,
            true,
            mtm,
        )
    }
    .ok_or("the PDF could not be printed")?;
    operation.setJobTitle(Some(&NSString::from_str(file_name)));
    operation.runOperation();
    Ok(())
}

/// Prints `pdf` by opening it, as `file_name`, in the default PDF viewer.
#[cfg(not(target_os = "macos"))]
pub fn print(pdf: &[u8], file_name: &str) -> Result<(), Box<dyn std::error::Error>> {
    open::that_detached(temp_copy(pdf, file_name)?)?;
    Ok(())
}

/// Writes `pdf` as `file_name` in a directory of its own. A new directory each
/// time keeps a viewer that holds the last file open (Windows) from blocking
/// the write. Nothing cleans it up; the system's temp policy does.
#[cfg(not(target_os = "macos"))]
fn temp_copy(pdf: &[u8], file_name: &str) -> std::io::Result<std::path::PathBuf> {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    let dir = std::env::temp_dir()
        .join("Otofu-print")
        .join(millis.to_string());
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(file_name);
    std::fs::write(&path, pdf)?;
    Ok(path)
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::temp_copy;

    #[test]
    fn print_writes_the_pdf_under_its_name_elsewhere() {
        let path = temp_copy(b"%PDF-1.7", "Sonata.pdf").unwrap();
        assert_eq!(path.file_name().unwrap(), "Sonata.pdf");
        assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.7");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
