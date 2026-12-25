# PDFium Dynamic Rendering and Redacted Page Replacement Export

We are replacing `pdfjs-dist` and `pdf-lib` with `pdfium-render` (loading a bundled architecture-matched `pdfium.dll` from the executable directory) for on-demand zoom-aware PDF rendering and **Redacted Page Replacement** export. During export, pages with zero **Mosaic Operations** remain untouched original vector pages (preserving selectable text, hyperlinks, and bookmarks), while each edited page has its existing page objects cleared in place and replaced with a `200 DPI` (capped at `8192px` longest side) JPEG (`quality = 92`) raster of the redacted composite.

## Considered Options

- **Pure-Rust `hayro` + `lopdf`**: Rejected as primary because complex CJK font encodings, transparency groups, and diverse real-world PDFs carry higher rendering compatibility risk than Chrome's battle-tested PDFium engine.
- **Full-page raster export matching v0.2.0**: Rejected because rasterizing untouched pages destroys vector text search/selection and inflates text-heavy PDFs by 10–100×.
- **Overlaying mosaic patches on top of existing PDF objects**: Rejected as a security/privacy defect—leaving original text objects underneath allows anyone to copy or extract redacted sensitive text from the exported PDF.
- **300 DPI lossless PNG page replacement**: Rejected as default because per-page output size increases 5–10×; `200 DPI` JPEG `q=92` matches v0.2.0 clarity while keeping multi-page PDF exports compact.

## Consequences

- Windows builds and NSIS/MSI installers must bundle the matching `pdfium.dll` beside the executable and never rely on system `PATH`.
- Clearing objects on the existing page handle rather than deleting and recreating the page preserves document outline/bookmark destinations pointing to that page.
- Automated PDF export tests must assert both invariants: zero extractable original text remains on edited pages, while unedited pages retain original vector text and bookmarks.
