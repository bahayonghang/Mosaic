use std::{fs::File, path::Path, sync::Arc};

use gpui_kit::{Context, Window};
use lopdf::{Document, Object, Stream, dictionary};
use mosaic_core::{
    image_loader::SourceImage,
    mosaic_types::{MosaicSizes, MosaicTool},
    pdf::{PdfCacheKey, open_pdf_metadata, render_pdf_page_rgba, zoom_render_dimensions},
    workspace::{DocumentKind, ImportDocumentInput},
};

use super::{Config, DocLoadState, MosaicShell};
use crate::shell::{ImageEditSession, PdfEditSession, quantize_pdf_render_zoom};

const SEED: usize = 19;
const BLOCK: u32 = 23;
const RADIUS: u32 = 47;

// Equal-energy stripes change phase across rows. A full block always contains
// both extremes, even after area filtering by the 0.5 PDF tier.
fn stripe(x: usize, y: usize) -> u8 {
    if (x % 23 < 11) ^ ((y / 17 + SEED) % 2 == 1) {
        255
    } else {
        0
    }
}

fn photo() -> Arc<SourceImage> {
    let mut rgba = vec![255; 6000 * 4000 * 4];
    for (y, row) in rgba
        .as_chunks_mut::<{ 6000 * 4 }>()
        .0
        .iter_mut()
        .enumerate()
    {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel[..3].fill(stripe(x, y));
        }
    }
    Arc::new(SourceImage::new(6000, 4000, rgba).unwrap())
}

fn pdf(path: &Path, zoom: f32) -> PdfEditSession {
    let mut doc = Document::with_version("1.4");
    let pages = doc.new_object_id();
    let texture = (0..2339)
        .flat_map(|y| (0..1654).map(move |x| stripe(x, y)))
        .collect();
    let image = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 1654, "Height" => 2339,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        texture,
    ));
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"q 595.44 0 0 842.04 0 0 cm /Texture Do Q".to_vec(),
    ));
    let kids: Vec<Object> = (0..3)
        .map(|_| {
            doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages, "Contents" => content,
                "MediaBox" => vec![0.into(), 0.into(), 595.44.into(), 842.04.into()],
                "Resources" => dictionary! { "XObject" => dictionary! { "Texture" => image } },
            })
            .into()
        })
        .collect();
    doc.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 3 }.into(),
    );
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    doc.save_to(&mut File::create_new(path).unwrap()).unwrap();
    let meta = open_pdf_metadata(path).unwrap();
    assert_eq!(meta.page_dimensions, [(1654, 2339); 3]);
    let mut session = PdfEditSession::from_meta(path.to_owned(), meta);
    let (w, h) = zoom_render_dimensions(1654, 2339, quantize_pdf_render_zoom(zoom));
    let source = render_pdf_page_rgba(path, 0, w, h).unwrap();
    let key = PdfCacheKey::new(0, w, h);
    session.page_cache.insert(key, source.clone());
    session.install_rendered_page(key, source, None);
    session
}

pub(super) fn install(
    config: &Config,
    shell: &mut MosaicShell,
    window: &mut Window,
    cx: &mut Context<MosaicShell>,
) {
    let sizes = MosaicSizes::clamped(BLOCK, RADIUS);
    let turns = config.turns();
    let (input, state) = if config.case.starts_with("pdf") {
        let path = config.dir.join("texture.pdf");
        let zoom = if config.case == "pdf27" { 0.27 } else { 1.0 };
        let mut session = pdf(&path, zoom);
        session.sizes = sizes;
        shell.viewport.set_document(1654, 2339, 0);
        shell.viewport.zoom_at_cursor(zoom, 0., 0.);
        (
            ImportDocumentInput::from_path(path, DocumentKind::Pdf),
            DocLoadState::ReadyPdf(session),
        )
    } else {
        let mut session = ImageEditSession::from_source(photo(), turns);
        session.sizes = sizes;
        shell.viewport.set_document(6000, 4000, turns);
        (
            ImportDocumentInput::from_path(config.dir.join("texture.png"), DocumentKind::Image),
            DocLoadState::ReadyImage(session),
        )
    };
    shell.workspace.import_batch(vec![input]);
    let id = shell.active_doc_id_owned().unwrap();
    if turns != 0 {
        shell
            .workspace
            .document_mut(&id)
            .unwrap()
            .rotate_quarter_turns(turns as i8);
    }
    shell.doc_sessions.insert(id, state);
    shell.active_tool = MosaicTool::Brush;
    shell.sync_page_nav(window, cx);
    shell.push_folder_tree_state(cx);
    cx.notify();
}
