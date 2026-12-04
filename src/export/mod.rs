//! Export boundary for `render::Solution`.
//!
//! The first export target is a small dependency-free PDF writer. It consumes only
//! the shared render model so GUI preview and file export stay aligned.

use std::{cmp::Ordering, collections::HashMap, fmt, fmt::Write as _, fs, io, path::Path};

use crate::domain::{CutPiece, LayoutKind, PieceId, Unit};
use crate::measurement::format_length;
use crate::render::{
    leftover_graphic_labels, leftover_table_label, piece_graphic_labels, sheet_cut_display_labels,
    solution_sheet_kerf_geometries, solution_sheet_uses_kerf_base, Cut, CutEdge, CutKerfGeometry,
    CutKerfLine, CutOrientation, LeafKind, LeftoverGraphicLabel, PlacedPiece, Rect, SliceNode,
    Solution, SolutionSheet,
};

const PAGE_WIDTH: f64 = 842.0;
const PAGE_HEIGHT: f64 = 595.0;
const MARGIN: f64 = 36.0;
const TABLE_MARGIN: f64 = 18.0;
const LAYOUT_DRAWING_AREA: PdfRect = PdfRect {
    x: MARGIN,
    y: 60.0,
    width: PAGE_WIDTH - MARGIN * 2.0,
    height: 420.0,
};
const TABLE_X: f64 = TABLE_MARGIN;
const TABLE_TOP_Y: f64 = 490.0;
const TABLE_WIDTH: f64 = PAGE_WIDTH - TABLE_MARGIN * 2.0;
const TABLE_ROW_HEIGHT: f64 = 16.0;
const TABLE_CELL_HORIZONTAL_PADDING: f64 = 3.0;
const CUT_LIST_ROWS_PER_PAGE: usize = 26;
const PDF_KERF_COLOR: (f64, f64, f64) = (1.0, 0.0, 0.0);
const PDF_ZERO_KERF_LINE_WIDTH: f64 = 1.0;
const PDF_MIN_VISIBLE_KERF_LINE_WIDTH: f64 = 1.0;

#[derive(Debug)]
pub enum PdfExportError {
    Io(io::Error),
}

impl fmt::Display for PdfExportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "PDF-Dateifehler: {error}"),
        }
    }
}

impl std::error::Error for PdfExportError {}

impl From<io::Error> for PdfExportError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[allow(clippy::missing_errors_doc)]
pub fn export_solution_pdf_file(
    path: impl AsRef<Path>,
    solution: &Solution,
    unit: Unit,
) -> Result<(), PdfExportError> {
    fs::write(path, export_solution_pdf_bytes(solution, unit))?;
    Ok(())
}

pub(crate) fn export_solution_pdf_file_with_labels(
    path: impl AsRef<Path>,
    solution: &Solution,
    unit: Unit,
    cut_pieces: &[CutPiece],
) -> Result<(), PdfExportError> {
    fs::write(
        path,
        export_solution_pdf_bytes_with_labels(solution, unit, cut_pieces),
    )?;
    Ok(())
}

#[must_use]
pub fn export_solution_pdf_bytes(solution: &Solution, unit: Unit) -> Vec<u8> {
    export_solution_pdf_bytes_with_labels(solution, unit, &[])
}

fn export_solution_pdf_bytes_with_labels(
    solution: &Solution,
    unit: Unit,
    cut_pieces: &[CutPiece],
) -> Vec<u8> {
    let cut_labels = cut_pieces
        .iter()
        .map(|piece| (piece.id, piece.label.as_str()))
        .collect::<HashMap<PieceId, _>>();
    let page_contents = if solution.sheets.is_empty() {
        vec![empty_solution_page_content()]
    } else {
        solution
            .sheets
            .iter()
            .enumerate()
            .flat_map(|(index, sheet)| {
                let display_labels = sheet_cut_display_labels(sheet);
                sheet_page_contents(index, sheet, solution, unit, &cut_labels, &display_labels)
            })
            .collect()
    };

    pdf_document(page_contents)
}

fn pdf_document(page_contents: Vec<String>) -> Vec<u8> {
    let page_count = page_contents.len();
    let italic_font_id = 4 + page_count * 2;
    let mut objects = Vec::with_capacity(4 + page_count * 2);
    let kids = (0..page_count)
        .map(|index| format!("{} 0 R", page_object_id(index)))
        .collect::<Vec<_>>()
        .join(" ");

    objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_string());
    objects.push(format!(
        "<< /Type /Pages /Kids [{kids}] /Count {page_count} >>"
    ));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());

    for (index, content) in page_contents.into_iter().enumerate() {
        let content_id = content_object_id(index);
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_WIDTH:.0} {PAGE_HEIGHT:.0}] /Resources << /Font << /F1 3 0 R /F2 {italic_font_id} 0 R >> >> /Contents {content_id} 0 R >>"
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{}endstream",
            content.len(),
            content
        ));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique >>".to_string());

    let mut pdf = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());

    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, object).as_bytes());
    }

    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");

    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }

    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );

    pdf
}

fn page_object_id(index: usize) -> usize {
    4 + index * 2
}

fn content_object_id(index: usize) -> usize {
    page_object_id(index) + 1
}

fn empty_solution_page_content() -> String {
    let mut content = String::new();
    add_text(
        &mut content,
        24.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN,
        "Freecut solution",
        false,
    );
    add_text(
        &mut content,
        12.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN - 30.0,
        "No sheets in solution.",
        false,
    );
    content
}

#[derive(Debug, Clone)]
enum CutListRow<'a> {
    Part {
        piece: &'a PlacedPiece,
        display_label: &'a str,
    },
    LeftoversHeading,
    Leftover(LeftoverGraphicLabel),
}

impl CutListRow<'_> {
    fn values(&self, unit: Unit, cut_labels: &HashMap<PieceId, &str>) -> Option<[String; 8]> {
        match self {
            Self::Part {
                piece,
                display_label,
            } => Some(cut_list_row_values(piece, display_label, unit, cut_labels)),
            Self::LeftoversHeading => None,
            Self::Leftover(label) => Some([
                String::new(),
                leftover_table_label(label.number),
                format_length(label.rect.x, unit),
                format_length(label.rect.y, unit),
                format_length(label.rect.width, unit),
                format_length(label.rect.length, unit),
                String::new(),
                String::new(),
            ]),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CutPlanStage {
    Rough,
    Finish,
    Cut,
}

impl CutPlanStage {
    fn label(self) -> &'static str {
        match self {
            Self::Rough => "Rough",
            Self::Finish => "Finish",
            Self::Cut => "Cut",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CutPlanStep {
    cut: Cut,
    stage: CutPlanStage,
    chunk_id: usize,
    part_label: Option<String>,
}

struct CutPlanPageMetadata {
    sheet_index: usize,
    page_index: usize,
    page_count: usize,
    total_steps: usize,
    margin_enabled: bool,
}

impl CutPlanStep {
    fn values(&self, step_number: usize, unit: Unit) -> [String; 8] {
        let work_rect = self.cut.work_rect();
        let full_span = match self.cut.orientation() {
            CutOrientation::Vertical => work_rect.length,
            CutOrientation::Horizontal => work_rect.width,
        };
        [
            step_number.to_string(),
            self.stage.label().to_string(),
            format!("Chunk {}", self.chunk_id),
            match self.cut.orientation() {
                CutOrientation::Vertical => "X",
                CutOrientation::Horizontal => "Y",
            }
            .to_string(),
            format_length(self.cut.offset(), unit),
            format_length(full_span, unit),
            format!(
                "{} x {}",
                format_length(work_rect.width, unit),
                format_length(work_rect.length, unit)
            ),
            self.part_label.clone().unwrap_or_default(),
        ]
    }
}

fn cut_list_rows_by_page<'a>(
    sheet: &'a SolutionSheet,
    display_labels: &'a [String],
) -> Vec<Vec<CutListRow<'a>>> {
    let rows = sheet
        .placed_pieces
        .iter()
        .zip(display_labels)
        .map(|(piece, display_label)| CutListRow::Part {
            piece,
            display_label,
        })
        .collect::<Vec<_>>();
    let mut pages = rows
        .chunks(CUT_LIST_ROWS_PER_PAGE)
        .map(|page| page.to_vec())
        .collect::<Vec<Vec<_>>>();

    let leftovers = leftover_graphic_labels(sheet);
    if !leftovers.is_empty() {
        let mut current = pages.pop().unwrap_or_default();
        if current.len() + 2 > CUT_LIST_ROWS_PER_PAGE {
            if !current.is_empty() {
                pages.push(current);
            }
            current = Vec::new();
        }

        current.push(CutListRow::LeftoversHeading);
        for label in leftovers {
            if current.len() == CUT_LIST_ROWS_PER_PAGE {
                pages.push(current);
                current = vec![CutListRow::LeftoversHeading];
            }
            current.push(CutListRow::Leftover(label));
        }
        pages.push(current);
    }

    if pages.is_empty() {
        pages.push(Vec::new());
    }
    pages
}

fn sheet_page_contents(
    index: usize,
    sheet: &SolutionSheet,
    solution: &Solution,
    unit: Unit,
    cut_labels: &HashMap<PieceId, &str>,
    display_labels: &[String],
) -> Vec<String> {
    let mut pages = vec![sheet_layout_page_content(
        index,
        sheet,
        solution,
        unit,
        cut_labels,
        display_labels,
    )];

    let table_pages = cut_list_rows_by_page(sheet, display_labels);
    for (page_index, rows) in table_pages.iter().enumerate() {
        pages.push(cut_list_page_content(
            index,
            page_index,
            table_pages.len(),
            sheet,
            rows,
            unit,
            cut_labels,
        ));
    }

    if let Some(steps) = cut_plan_steps(sheet, solution, display_labels, cut_labels) {
        let plan_pages = if steps.is_empty() {
            vec![Vec::new()]
        } else {
            steps
                .chunks(CUT_LIST_ROWS_PER_PAGE)
                .map(<[CutPlanStep]>::to_vec)
                .collect()
        };
        for (page_index, rows) in plan_pages.iter().enumerate() {
            pages.push(cut_plan_page_content(
                CutPlanPageMetadata {
                    sheet_index: index,
                    page_index,
                    page_count: plan_pages.len(),
                    total_steps: steps.len(),
                    margin_enabled: solution
                        .part_margin
                        .map(|margin| margin > 0)
                        .unwrap_or(false),
                },
                sheet,
                rows,
                unit,
            ));
        }
    }

    pages
}

fn sheet_layout_page_content(
    index: usize,
    sheet: &SolutionSheet,
    solution: &Solution,
    unit: Unit,
    cut_labels: &HashMap<PieceId, &str>,
    display_labels: &[String],
) -> String {
    let mut content = String::new();
    let title = format!(
        "Freecut solution - Sheet {} - Stock #{}",
        index + 1,
        sheet.stock_id.0
    );
    add_text(
        &mut content,
        18.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN,
        &title,
        false,
    );

    let mut subtitle = match solution.fitness {
        Some(fitness) => format!(
            "Size {} x {} {} - {} cut(s) - fitness {:.3}",
            format_length(sheet.width, unit),
            format_length(sheet.length, unit),
            unit_label(unit),
            sheet.placed_pieces.len(),
            fitness
        ),
        None => format!(
            "Size {} x {} {} - {} cut(s)",
            format_length(sheet.width, unit),
            format_length(sheet.length, unit),
            unit_label(unit),
            sheet.placed_pieces.len()
        ),
    };
    if let Some(part_margin) = solution.part_margin {
        write!(
            subtitle,
            " - shared saw-cut margin {} {} per side",
            format_length(part_margin, unit),
            unit_label(unit)
        )
        .expect("writing to a String cannot fail");
    }
    add_text(
        &mut content,
        10.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN - 22.0,
        &subtitle,
        false,
    );

    if let Some(transform) = SheetPdfTransform::new(sheet, LAYOUT_DRAWING_AREA) {
        add_filled_rect(
            &mut content,
            transform.sheet_pdf_rect(),
            sheet_base_fill(sheet, solution.layout),
            Some((0.0, 0.0, 0.0)),
            1.0,
        );

        for waste in &sheet.waste {
            add_filled_rect(
                &mut content,
                transform.rect_to_pdf(*waste),
                (0.92, 0.92, 0.92),
                None,
                0.0,
            );
        }

        add_leftover_labels(&mut content, &transform, sheet);

        for (piece, display_label) in sheet.placed_pieces.iter().zip(display_labels) {
            add_piece(
                &mut content,
                &transform,
                sheet,
                piece,
                display_label,
                cut_labels,
            );
        }

        add_kerf_geometries(&mut content, &transform, sheet, solution.layout);
    } else {
        add_text(
            &mut content,
            12.0,
            LAYOUT_DRAWING_AREA.x,
            LAYOUT_DRAWING_AREA.y + LAYOUT_DRAWING_AREA.height - 20.0,
            "Sheet has invalid dimensions.",
            false,
        );
    }

    add_text(
        &mut content,
        9.0,
        MARGIN,
        38.0,
        &format!(
            "Cut rectangles use render coordinates in {}; the following page contains the sheet cut list.",
            unit_label(unit)
        ),
        false,
    );
    content
}

fn add_piece(
    content: &mut String,
    transform: &SheetPdfTransform,
    sheet: &SolutionSheet,
    piece: &PlacedPiece,
    display_label: &str,
    cut_labels: &HashMap<PieceId, &str>,
) {
    let rect = transform.rect_to_pdf(piece.rect);
    let fill = if piece.rotated {
        (0.70, 0.86, 1.0)
    } else {
        (0.74, 0.92, 0.78)
    };
    add_filled_rect(content, rect, fill, None, 0.0);

    add_piece_labels(
        content,
        rect,
        sheet,
        piece,
        display_label,
        transform.scale,
        cut_labels,
    );
}

fn add_piece_labels(
    content: &mut String,
    rect: PdfRect,
    sheet: &SolutionSheet,
    piece: &PlacedPiece,
    display_label: &str,
    scale: f64,
    cut_labels: &HashMap<PieceId, &str>,
) {
    let name = cut_labels
        .get(&piece.cut_id)
        .filter(|label| !label.trim().is_empty())
        .copied();
    let labels = piece_graphic_labels(sheet, piece, display_label, name);
    if labels.is_empty() {
        return;
    }

    let _ = writeln!(
        content,
        "q {:.2} {:.2} {:.2} {:.2} re W n",
        rect.x, rect.y, rect.width, rect.height
    );
    for label in labels {
        let font_size = label.font_size * scale;
        let x = rect.x + label.x * scale;
        let baseline = rect.y + rect.height - (label.top + label.font_size * 0.8) * scale;
        add_text(content, font_size, x, baseline, &label.text, false);
    }
    content.push_str("Q\n");
}

fn add_leftover_labels(content: &mut String, transform: &SheetPdfTransform, sheet: &SolutionSheet) {
    for label in leftover_graphic_labels(sheet) {
        if label.font_size <= 0.0 {
            continue;
        }

        let rect = transform.rect_to_pdf(label.rect);
        let _ = writeln!(
            content,
            "q {:.2} {:.2} {:.2} {:.2} re W n",
            rect.x, rect.y, rect.width, rect.height
        );
        let font_size = label.font_size * transform.scale;
        let x = rect.x + label.x * transform.scale;
        let baseline = rect.y + rect.height - (label.top + label.font_size * 0.8) * transform.scale;
        add_text(content, font_size, x, baseline, &label.text, false);
        content.push_str("Q\n");
    }
}

fn sheet_base_fill(sheet: &SolutionSheet, layout: LayoutKind) -> (f64, f64, f64) {
    if solution_sheet_uses_kerf_base(sheet, layout) {
        PDF_KERF_COLOR
    } else {
        (0.98, 0.98, 0.98)
    }
}

fn add_kerf_geometries(
    content: &mut String,
    transform: &SheetPdfTransform,
    sheet: &SolutionSheet,
    layout: LayoutKind,
) {
    for geometry in solution_sheet_kerf_geometries(sheet, layout) {
        match geometry {
            CutKerfGeometry::KerfRect(rect) => {
                let pdf_rect = transform.rect_to_pdf(rect);
                add_filled_rect(content, pdf_rect, PDF_KERF_COLOR, None, 0.0);
                if let Some([start, end]) = thin_pdf_kerf_rect_center_line(pdf_rect) {
                    add_colored_line(
                        content,
                        start,
                        end,
                        PDF_KERF_COLOR,
                        PDF_MIN_VISIBLE_KERF_LINE_WIDTH,
                    );
                }
            }
            CutKerfGeometry::ZeroKerfLine(line) => {
                let [start, end] = transform.kerf_line_to_pdf_points(line);
                add_colored_line(
                    content,
                    start,
                    end,
                    PDF_KERF_COLOR,
                    PDF_ZERO_KERF_LINE_WIDTH,
                );
            }
        }
    }
}

fn cut_plan_steps(
    sheet: &SolutionSheet,
    solution: &Solution,
    display_labels: &[String],
    cut_labels: &HashMap<PieceId, &str>,
) -> Option<Vec<CutPlanStep>> {
    if solution.layout != LayoutKind::Guillotine {
        return None;
    }

    let guide = sheet.cutting_guide.as_ref()?;
    let margin_enabled = solution
        .part_margin
        .map(|margin| margin > 0)
        .unwrap_or(false);
    let mut steps = Vec::new();
    if margin_enabled {
        let piece_chunks = collect_rough_cut_steps(guide, &mut steps);
        let mut finish_order = sheet
            .placed_pieces
            .iter()
            .zip(display_labels)
            .collect::<Vec<_>>();
        finish_order.sort_by_key(|(piece, _)| {
            (
                piece.rect.y,
                piece.rect.x,
                piece.rect.length,
                piece.rect.width,
                piece.cut_id.0,
                piece.instance,
            )
        });

        for (piece, display_label) in finish_order {
            let (panel, chunk_id) = piece_chunks
                .get(&(piece.cut_id, piece.instance))
                .copied()
                .expect("margin-aware guide contains every placed part");
            let part_label = cut_labels
                .get(&piece.cut_id)
                .map(|name| format!("#{display_label} {name}"))
                .unwrap_or_else(|| format!("#{display_label}"));
            append_finish_cut_steps(
                panel,
                piece.rect,
                chunk_id,
                part_label,
                solution.kerf_width,
                &mut steps,
            );
        }
    } else {
        let mut next_chunk_id = 1;
        collect_cut_steps_preorder(guide, &mut next_chunk_id, &mut steps);
    }
    Some(steps)
}

#[derive(Clone, Copy)]
struct RoughCutCandidate<'a> {
    node: &'a SliceNode,
    chunk_id: usize,
}

fn collect_rough_cut_steps(
    guide: &SliceNode,
    steps: &mut Vec<CutPlanStep>,
) -> HashMap<(PieceId, u32), (Rect, usize)> {
    let mut candidates = Vec::new();
    let mut piece_chunks = HashMap::new();
    let mut next_chunk_id = 2;
    enqueue_rough_chunk(guide, 1, &mut candidates, &mut piece_chunks);

    while !candidates.is_empty() {
        candidates.sort_by(compare_rough_cut_candidates);
        let candidate = candidates.pop().expect("rough cut candidate exists");

        match candidate.node {
            SliceNode::Cut { cut, first, second } => {
                steps.push(CutPlanStep {
                    cut: *cut,
                    stage: CutPlanStage::Rough,
                    chunk_id: candidate.chunk_id,
                    part_label: None,
                });
                let first_chunk_id = next_chunk_id;
                next_chunk_id += 1;
                enqueue_rough_chunk(first, first_chunk_id, &mut candidates, &mut piece_chunks);
                let second_chunk_id = next_chunk_id;
                next_chunk_id += 1;
                enqueue_rough_chunk(second, second_chunk_id, &mut candidates, &mut piece_chunks);
            }
            SliceNode::EdgeCut { cut, remaining } => {
                steps.push(CutPlanStep {
                    cut: *cut,
                    stage: CutPlanStage::Rough,
                    chunk_id: candidate.chunk_id,
                    part_label: None,
                });
                let remaining_chunk_id = next_chunk_id;
                next_chunk_id += 1;
                enqueue_rough_chunk(
                    remaining,
                    remaining_chunk_id,
                    &mut candidates,
                    &mut piece_chunks,
                );
            }
            SliceNode::Leaf { .. } => unreachable!("only cut nodes are queued"),
        }
    }

    piece_chunks
}

fn enqueue_rough_chunk<'a>(
    node: &'a SliceNode,
    chunk_id: usize,
    candidates: &mut Vec<RoughCutCandidate<'a>>,
    piece_chunks: &mut HashMap<(PieceId, u32), (Rect, usize)>,
) {
    match node {
        SliceNode::Cut { .. } | SliceNode::EdgeCut { .. } => {
            candidates.push(RoughCutCandidate { node, chunk_id });
        }
        SliceNode::Leaf {
            rect,
            kind: LeafKind::CutPiece { cut_id, instance },
        } => {
            piece_chunks.insert((*cut_id, *instance), (*rect, chunk_id));
        }
        SliceNode::Leaf {
            kind: LeafKind::Waste,
            ..
        } => {}
    }
}

fn compare_rough_cut_candidates(
    left: &RoughCutCandidate<'_>,
    right: &RoughCutCandidate<'_>,
) -> Ordering {
    let left_cut = candidate_cut(left.node);
    let right_cut = candidate_cut(right.node);
    let left_rect = left_cut.work_rect();
    let right_rect = right_cut.work_rect();
    let left_area = u64::from(left_rect.width) * u64::from(left_rect.length);
    let right_area = u64::from(right_rect.width) * u64::from(right_rect.length);
    left_area
        .cmp(&right_area)
        .then_with(|| right_rect.y.cmp(&left_rect.y))
        .then_with(|| right_rect.x.cmp(&left_rect.x))
        .then_with(|| {
            cut_orientation_priority(left_cut.orientation())
                .cmp(&cut_orientation_priority(right_cut.orientation()))
        })
        .then_with(|| right.chunk_id.cmp(&left.chunk_id))
}

fn candidate_cut(node: &SliceNode) -> &Cut {
    match node {
        SliceNode::Cut { cut, .. } | SliceNode::EdgeCut { cut, .. } => cut,
        SliceNode::Leaf { .. } => unreachable!("only cut nodes are queued"),
    }
}

fn cut_orientation_priority(orientation: CutOrientation) -> u8 {
    match orientation {
        CutOrientation::Horizontal => 0,
        CutOrientation::Vertical => 1,
    }
}

fn append_finish_cut_steps(
    mut panel: Rect,
    part: Rect,
    chunk_id: usize,
    part_label: String,
    kerf_width: u32,
    steps: &mut Vec<CutPlanStep>,
) {
    while panel != part {
        let (cut, next_panel) = finish_cut_for_panel(panel, part, kerf_width)
            .expect("rough chunks can be trimmed to their placed part");
        steps.push(CutPlanStep {
            cut,
            stage: CutPlanStage::Finish,
            chunk_id,
            part_label: Some(part_label.clone()),
        });
        panel = next_panel;
    }
}

fn collect_cut_steps_preorder(
    node: &SliceNode,
    next_chunk_id: &mut usize,
    steps: &mut Vec<CutPlanStep>,
) {
    let chunk_id = *next_chunk_id;
    *next_chunk_id += 1;

    match node {
        SliceNode::Cut { cut, first, second } => {
            steps.push(CutPlanStep {
                cut: *cut,
                stage: CutPlanStage::Cut,
                chunk_id,
                part_label: None,
            });
            collect_cut_steps_preorder(first, next_chunk_id, steps);
            collect_cut_steps_preorder(second, next_chunk_id, steps);
        }
        SliceNode::EdgeCut { cut, remaining } => {
            steps.push(CutPlanStep {
                cut: *cut,
                stage: CutPlanStage::Cut,
                chunk_id,
                part_label: None,
            });
            collect_cut_steps_preorder(remaining, next_chunk_id, steps);
        }
        SliceNode::Leaf { .. } => {}
    }
}

fn finish_cut_for_panel(panel: Rect, part: Rect, kerf_width: u32) -> Option<(Cut, Rect)> {
    if !rect_contains(panel, part) {
        return None;
    }

    for orientation in [CutOrientation::Vertical, CutOrientation::Horizontal] {
        let panel_start = rect_axis_origin(panel, orientation);
        let panel_end = panel_start.checked_add(rect_axis_span(panel, orientation))?;
        let part_start = rect_axis_origin(part, orientation);
        let part_end = part_start.checked_add(rect_axis_span(part, orientation))?;

        for (edge, margin) in [
            (CutEdge::Start, part_start.checked_sub(panel_start)?),
            (CutEdge::End, panel_end.checked_sub(part_end)?),
        ] {
            if margin == 0 {
                continue;
            }

            let cut = if margin <= kerf_width {
                Cut::edge_trim(panel, orientation, edge, margin, kerf_width)?
            } else {
                let offset = match edge {
                    CutEdge::Start => margin - kerf_width,
                    CutEdge::End => rect_axis_span(panel, orientation) - margin,
                };
                Cut::new(panel, orientation, offset, kerf_width)?
            };
            let next_panel = trim_panel_at_edge(panel, orientation, edge, margin)?;
            return Some((cut, next_panel));
        }
    }

    None
}

fn rect_contains(outer: Rect, inner: Rect) -> bool {
    let Some(inner_right) = inner.x.checked_add(inner.width) else {
        return false;
    };
    let Some(inner_bottom) = inner.y.checked_add(inner.length) else {
        return false;
    };
    let Some(outer_right) = outer.x.checked_add(outer.width) else {
        return false;
    };
    let Some(outer_bottom) = outer.y.checked_add(outer.length) else {
        return false;
    };

    inner.x >= outer.x
        && inner.y >= outer.y
        && inner_right <= outer_right
        && inner_bottom <= outer_bottom
}

fn rect_axis_origin(rect: Rect, orientation: CutOrientation) -> u32 {
    match orientation {
        CutOrientation::Horizontal => rect.y,
        CutOrientation::Vertical => rect.x,
    }
}

fn rect_axis_span(rect: Rect, orientation: CutOrientation) -> u32 {
    match orientation {
        CutOrientation::Horizontal => rect.length,
        CutOrientation::Vertical => rect.width,
    }
}

fn trim_panel_at_edge(
    panel: Rect,
    orientation: CutOrientation,
    edge: CutEdge,
    margin: u32,
) -> Option<Rect> {
    match (orientation, edge) {
        (CutOrientation::Vertical, CutEdge::Start) => Some(Rect {
            x: panel.x.checked_add(margin)?,
            width: panel.width.checked_sub(margin)?,
            ..panel
        }),
        (CutOrientation::Vertical, CutEdge::End) => Some(Rect {
            width: panel.width.checked_sub(margin)?,
            ..panel
        }),
        (CutOrientation::Horizontal, CutEdge::Start) => Some(Rect {
            y: panel.y.checked_add(margin)?,
            length: panel.length.checked_sub(margin)?,
            ..panel
        }),
        (CutOrientation::Horizontal, CutEdge::End) => Some(Rect {
            length: panel.length.checked_sub(margin)?,
            ..panel
        }),
    }
}

fn cut_plan_page_content(
    metadata: CutPlanPageMetadata,
    sheet: &SolutionSheet,
    steps: &[CutPlanStep],
    unit: Unit,
) -> String {
    let mut content = String::new();
    let title = format!(
        "Cut plan - Sheet {} - Stock #{}",
        metadata.sheet_index + 1,
        sheet.stock_id.0
    );
    add_text(
        &mut content,
        18.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN,
        &title,
        false,
    );
    add_text(
        &mut content,
        10.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN - 22.0,
        &format!(
            "{} step(s) - {} - table page {} of {}",
            metadata.total_steps,
            if metadata.margin_enabled {
                r"rough cuts split chunks as evenly as possible \(X first\), then finishes go top-left to bottom-right"
            } else {
                "cuts follow the guillotine guide order"
            },
            metadata.page_index + 1,
            metadata.page_count
        ),
        false,
    );
    add_text(
        &mut content,
        9.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN - 34.0,
        "Positions are relative to the current chunk; every cut spans the full chunk.",
        false,
    );

    let step_offset = metadata.page_index * CUT_LIST_ROWS_PER_PAGE;
    let table_layout = cut_plan_table_layout(steps, unit, step_offset);
    add_cut_list_table_header(&mut content, &table_layout);
    if steps.is_empty() {
        add_text(
            &mut content,
            9.0,
            TABLE_X + 8.0,
            TABLE_TOP_Y - TABLE_ROW_HEIGHT - 11.0,
            "No cuts required.",
            false,
        );
        return content;
    }

    for (index, step) in steps.iter().enumerate() {
        let row_index = f64::from(u16::try_from(index).expect("cut plan row index fits in u16"));
        let row_top_y = TABLE_TOP_Y - TABLE_ROW_HEIGHT * (row_index + 1.0);
        let values = step.values(step_offset + index + 1, unit);
        add_cut_plan_table_row(
            &mut content,
            row_top_y,
            &values,
            index % 2 == 1,
            &table_layout,
        );
    }

    content
}

fn cut_list_page_content(
    sheet_index: usize,
    page_index: usize,
    page_count: usize,
    sheet: &SolutionSheet,
    rows: &[CutListRow<'_>],
    unit: Unit,
    cut_labels: &HashMap<PieceId, &str>,
) -> String {
    let mut content = String::new();
    let title = format!(
        "Cut list - Sheet {} - Stock #{}",
        sheet_index + 1,
        sheet.stock_id.0
    );
    add_text(
        &mut content,
        18.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN,
        &title,
        false,
    );
    add_text(
        &mut content,
        10.0,
        MARGIN,
        PAGE_HEIGHT - MARGIN - 22.0,
        &format!(
            "{} total cut(s) - table page {} of {}",
            sheet.placed_pieces.len(),
            page_index + 1,
            page_count
        ),
        false,
    );

    let table_layout = cut_list_table_layout(rows, unit, cut_labels);
    add_cut_list_table_header(&mut content, &table_layout);

    if rows.is_empty() {
        add_text(
            &mut content,
            9.0,
            TABLE_X + 8.0,
            TABLE_TOP_Y - TABLE_ROW_HEIGHT - 11.0,
            "No cuts on this sheet.",
            false,
        );
        return content;
    }

    for (index, row) in rows.iter().enumerate() {
        let row_index = f64::from(u16::try_from(index).expect("cut list row index fits in u16"));
        let row_top_y = TABLE_TOP_Y - TABLE_ROW_HEIGHT * (row_index + 1.0);
        add_cut_list_table_row(
            &mut content,
            row_top_y,
            row,
            index % 2 == 1,
            unit,
            cut_labels,
            &table_layout,
        );
    }

    content
}

fn add_cut_list_table_header(content: &mut String, table_layout: &CutListTableLayout) {
    let header = PdfRect {
        x: TABLE_X,
        y: TABLE_TOP_Y - TABLE_ROW_HEIGHT,
        width: table_layout.width,
        height: TABLE_ROW_HEIGHT,
    };
    add_filled_rect(
        content,
        header,
        (0.86, 0.89, 0.92),
        Some((0.62, 0.67, 0.72)),
        0.6,
    );

    for column in &table_layout.columns {
        add_cut_list_cell_text(
            content,
            8.0,
            PdfRect {
                x: column.x,
                y: TABLE_TOP_Y - TABLE_ROW_HEIGHT,
                width: column.width,
                height: TABLE_ROW_HEIGHT,
            },
            &column.label,
            true,
            false,
        );
        add_vertical_line(
            content,
            column.x,
            TABLE_TOP_Y,
            TABLE_TOP_Y - TABLE_ROW_HEIGHT,
        );
    }
    add_vertical_line(
        content,
        TABLE_X + table_layout.width,
        TABLE_TOP_Y,
        TABLE_TOP_Y - TABLE_ROW_HEIGHT,
    );
}

fn add_cut_list_table_row(
    content: &mut String,
    row_top_y: f64,
    row: &CutListRow<'_>,
    shaded: bool,
    unit: Unit,
    cut_labels: &HashMap<PieceId, &str>,
    table_layout: &CutListTableLayout,
) {
    if matches!(row, CutListRow::LeftoversHeading) {
        add_filled_rect(
            content,
            PdfRect {
                x: TABLE_X,
                y: row_top_y - TABLE_ROW_HEIGHT,
                width: table_layout.width,
                height: TABLE_ROW_HEIGHT,
            },
            (0.90, 0.92, 0.94),
            Some((0.78, 0.82, 0.86)),
            0.35,
        );
        add_text(
            content,
            8.0,
            TABLE_X + TABLE_CELL_HORIZONTAL_PADDING,
            row_top_y - TABLE_ROW_HEIGHT + 5.0,
            "Leftovers",
            true,
        );
        return;
    }

    let fill = if shaded {
        (0.96, 0.97, 0.98)
    } else {
        (1.0, 1.0, 1.0)
    };
    add_filled_rect(
        content,
        PdfRect {
            x: TABLE_X,
            y: row_top_y - TABLE_ROW_HEIGHT,
            width: table_layout.width,
            height: TABLE_ROW_HEIGHT,
        },
        fill,
        Some((0.78, 0.82, 0.86)),
        0.35,
    );

    let values = row
        .values(unit, cut_labels)
        .expect("non-heading rows have table values");
    let italic = matches!(row, CutListRow::Leftover(_));

    for (column, value) in table_layout.columns.iter().zip(values) {
        add_cut_list_cell_text(
            content,
            8.0,
            PdfRect {
                x: column.x,
                y: row_top_y - TABLE_ROW_HEIGHT,
                width: column.width,
                height: TABLE_ROW_HEIGHT,
            },
            &value,
            false,
            italic,
        );
        add_vertical_line(content, column.x, row_top_y, row_top_y - TABLE_ROW_HEIGHT);
    }
    add_vertical_line(
        content,
        TABLE_X + table_layout.width,
        row_top_y,
        row_top_y - TABLE_ROW_HEIGHT,
    );
}

fn add_cut_list_cell_text(
    content: &mut String,
    font_size: f64,
    cell: PdfRect,
    text: &str,
    bold_hint: bool,
    italic: bool,
) {
    let horizontal_padding = TABLE_CELL_HORIZONTAL_PADDING;
    let text_width = (cell.width - horizontal_padding * 2.0).max(0.0);
    let fitted_text = fit_cut_list_text(text, text_width, font_size);
    let _ = writeln!(
        content,
        "q {:.2} {:.2} {:.2} {:.2} re W n",
        cell.x + horizontal_padding,
        cell.y,
        text_width,
        cell.height
    );
    if italic {
        add_italic_text(
            content,
            font_size,
            cell.x + horizontal_padding,
            cell.y + 5.0,
            &fitted_text,
        );
    } else {
        add_text(
            content,
            font_size,
            cell.x + horizontal_padding,
            cell.y + 5.0,
            &fitted_text,
            bold_hint,
        );
    }
    content.push_str("Q\n");
}

fn fit_cut_list_text(text: &str, available_width: f64, font_size: f64) -> String {
    let character_width = font_size * 0.6;
    let mut max_characters = 0;
    let mut text_width = 0.0;
    while text_width + character_width <= available_width + 0.01 {
        max_characters += 1;
        text_width += character_width;
    }

    let characters = text.chars().collect::<Vec<_>>();
    if characters.len() <= max_characters {
        return text.to_string();
    }

    if max_characters <= 3 {
        return characters.into_iter().take(max_characters).collect();
    }

    let mut fitted = characters
        .into_iter()
        .take(max_characters - 3)
        .collect::<String>();
    fitted.push_str("...");
    fitted
}

fn cut_list_row_values(
    piece: &PlacedPiece,
    display_label: &str,
    unit: Unit,
    cut_labels: &HashMap<PieceId, &str>,
) -> [String; 8] {
    [
        format!("#{display_label}"),
        part_name(piece, cut_labels),
        format_length(piece.rect.x, unit),
        format_length(piece.rect.y, unit),
        format_length(piece.rect.width, unit),
        format_length(piece.rect.length, unit),
        if piece.rotated { "rotated" } else { "fixed" }.to_string(),
        pattern_label(piece.pattern).to_string(),
    ]
}

#[derive(Debug, Clone, Copy)]
struct CutListColumnDefinition {
    label: &'static str,
    minimum_width: f64,
}

impl CutListColumnDefinition {
    fn label(self, unit: Unit) -> String {
        if matches!(self.label, "X" | "Y" | "Width" | "Length") {
            format!("{} ({})", self.label, unit_label(unit))
        } else {
            self.label.to_string()
        }
    }
}

const CUT_LIST_COLUMN_DEFINITIONS: [CutListColumnDefinition; 8] = [
    CutListColumnDefinition {
        label: "H-V ID",
        minimum_width: 52.0,
    },
    CutListColumnDefinition {
        label: "Part",
        minimum_width: 52.0,
    },
    CutListColumnDefinition {
        label: "X",
        minimum_width: 34.0,
    },
    CutListColumnDefinition {
        label: "Y",
        minimum_width: 34.0,
    },
    CutListColumnDefinition {
        label: "Width",
        minimum_width: 44.0,
    },
    CutListColumnDefinition {
        label: "Length",
        minimum_width: 44.0,
    },
    CutListColumnDefinition {
        label: "Rotation",
        minimum_width: 48.0,
    },
    CutListColumnDefinition {
        label: "Pattern",
        minimum_width: 58.0,
    },
];

const CUT_PLAN_COLUMN_DEFINITIONS: [CutListColumnDefinition; 8] = [
    CutListColumnDefinition {
        label: "Step",
        minimum_width: 36.0,
    },
    CutListColumnDefinition {
        label: "Stage",
        minimum_width: 50.0,
    },
    CutListColumnDefinition {
        label: "Chunk",
        minimum_width: 58.0,
    },
    CutListColumnDefinition {
        label: "Axis",
        minimum_width: 34.0,
    },
    CutListColumnDefinition {
        label: "Position",
        minimum_width: 74.0,
    },
    CutListColumnDefinition {
        label: "Full span",
        minimum_width: 74.0,
    },
    CutListColumnDefinition {
        label: "Chunk size",
        minimum_width: 86.0,
    },
    CutListColumnDefinition {
        label: "Part",
        minimum_width: 80.0,
    },
];

#[derive(Debug, Clone, PartialEq)]
struct CutListColumn {
    label: String,
    x: f64,
    width: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct CutListTableLayout {
    columns: Vec<CutListColumn>,
    width: f64,
}

fn cut_list_table_layout(
    rows: &[CutListRow<'_>],
    unit: Unit,
    cut_labels: &HashMap<PieceId, &str>,
) -> CutListTableLayout {
    let mut desired_widths = CUT_LIST_COLUMN_DEFINITIONS
        .iter()
        .map(|column| {
            column.minimum_width.max(
                estimated_pdf_text_width(&column.label(unit), 8.0)
                    + TABLE_CELL_HORIZONTAL_PADDING * 2.0,
            )
        })
        .collect::<Vec<_>>();

    for row in rows {
        if let Some(values) = row.values(unit, cut_labels) {
            for (width, value) in desired_widths.iter_mut().zip(values) {
                *width = width.max(
                    estimated_pdf_text_width(&value, 8.0) + TABLE_CELL_HORIZONTAL_PADDING * 2.0,
                );
            }
        }
    }

    let minimum_total = CUT_LIST_COLUMN_DEFINITIONS
        .iter()
        .map(|column| column.minimum_width)
        .sum::<f64>();
    let desired_growth = desired_widths
        .iter()
        .zip(CUT_LIST_COLUMN_DEFINITIONS)
        .map(|(width, column)| width - column.minimum_width)
        .sum::<f64>();
    let available_growth = TABLE_WIDTH - minimum_total;
    let growth_scale = if desired_growth > available_growth {
        available_growth / desired_growth
    } else {
        1.0
    };

    let mut x = TABLE_X;
    let columns = CUT_LIST_COLUMN_DEFINITIONS
        .iter()
        .zip(desired_widths)
        .map(|(definition, desired_width)| {
            let width = definition.minimum_width
                + (desired_width - definition.minimum_width) * growth_scale;
            let column = CutListColumn {
                label: definition.label(unit),
                x,
                width,
            };
            x += width;
            column
        })
        .collect();

    CutListTableLayout {
        columns,
        width: x - TABLE_X,
    }
}

fn cut_plan_table_layout(
    steps: &[CutPlanStep],
    unit: Unit,
    step_offset: usize,
) -> CutListTableLayout {
    let mut desired_widths = CUT_PLAN_COLUMN_DEFINITIONS
        .iter()
        .map(|column| {
            column.minimum_width.max(
                estimated_pdf_text_width(&cut_plan_column_label(column.label, unit), 8.0)
                    + TABLE_CELL_HORIZONTAL_PADDING * 2.0,
            )
        })
        .collect::<Vec<_>>();

    for (index, step) in steps.iter().enumerate() {
        for (width, value) in desired_widths
            .iter_mut()
            .zip(step.values(step_offset + index + 1, unit))
        {
            *width = width
                .max(estimated_pdf_text_width(&value, 8.0) + TABLE_CELL_HORIZONTAL_PADDING * 2.0);
        }
    }

    let minimum_total = CUT_PLAN_COLUMN_DEFINITIONS
        .iter()
        .map(|column| column.minimum_width)
        .sum::<f64>();
    let desired_growth = desired_widths
        .iter()
        .zip(CUT_PLAN_COLUMN_DEFINITIONS)
        .map(|(width, column)| width - column.minimum_width)
        .sum::<f64>();
    let available_growth = TABLE_WIDTH - minimum_total;
    let growth_scale = if desired_growth > available_growth {
        available_growth / desired_growth
    } else {
        1.0
    };

    let mut x = TABLE_X;
    let columns = CUT_PLAN_COLUMN_DEFINITIONS
        .iter()
        .zip(desired_widths)
        .map(|(definition, desired_width)| {
            let width = definition.minimum_width
                + (desired_width - definition.minimum_width) * growth_scale;
            let column = CutListColumn {
                label: cut_plan_column_label(definition.label, unit),
                x,
                width,
            };
            x += width;
            column
        })
        .collect();

    CutListTableLayout {
        columns,
        width: x - TABLE_X,
    }
}

fn cut_plan_column_label(label: &str, unit: Unit) -> String {
    match label {
        "Position" | "Full span" | "Chunk size" => {
            format!("{label} ({})", unit_label(unit))
        }
        _ => label.to_string(),
    }
}

fn add_cut_plan_table_row(
    content: &mut String,
    row_top_y: f64,
    values: &[String; 8],
    shaded: bool,
    table_layout: &CutListTableLayout,
) {
    let fill = if shaded {
        (0.96, 0.97, 0.98)
    } else {
        (1.0, 1.0, 1.0)
    };
    add_filled_rect(
        content,
        PdfRect {
            x: TABLE_X,
            y: row_top_y - TABLE_ROW_HEIGHT,
            width: table_layout.width,
            height: TABLE_ROW_HEIGHT,
        },
        fill,
        Some((0.78, 0.82, 0.86)),
        0.35,
    );

    for (column, value) in table_layout.columns.iter().zip(values) {
        add_cut_list_cell_text(
            content,
            8.0,
            PdfRect {
                x: column.x,
                y: row_top_y - TABLE_ROW_HEIGHT,
                width: column.width,
                height: TABLE_ROW_HEIGHT,
            },
            value,
            false,
            false,
        );
        add_vertical_line(content, column.x, row_top_y, row_top_y - TABLE_ROW_HEIGHT);
    }
    add_vertical_line(
        content,
        TABLE_X + table_layout.width,
        row_top_y,
        row_top_y - TABLE_ROW_HEIGHT,
    );
}

fn estimated_pdf_text_width(text: &str, font_size: f64) -> f64 {
    text.chars().fold(0.0, |width, _| width + font_size * 0.6)
}

fn pattern_label(pattern: crate::domain::PatternDirection) -> &'static str {
    match pattern {
        crate::domain::PatternDirection::None => "none",
        crate::domain::PatternDirection::ParallelToWidth => "parallel width",
        crate::domain::PatternDirection::ParallelToLength => "parallel length",
    }
}

fn unit_label(unit: Unit) -> &'static str {
    match unit {
        Unit::Millimeter => "mm",
        Unit::Inch => "inch",
        Unit::Foot => "foot",
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SheetPdfTransform {
    origin_x: f64,
    origin_y: f64,
    sheet_width: f64,
    sheet_length: f64,
    scale: f64,
}

impl SheetPdfTransform {
    fn new(sheet: &SolutionSheet, area: PdfRect) -> Option<Self> {
        if sheet.width == 0 || sheet.length == 0 {
            return None;
        }

        let sheet_width = f64::from(sheet.width);
        let sheet_length = f64::from(sheet.length);
        let scale = (area.width / sheet_width).min(area.height / sheet_length);
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }

        let drawn_width = sheet_width * scale;
        let drawn_height = sheet_length * scale;

        Some(Self {
            origin_x: area.x + (area.width - drawn_width) / 2.0,
            origin_y: area.y + (area.height - drawn_height) / 2.0,
            sheet_width,
            sheet_length,
            scale,
        })
    }

    fn sheet_pdf_rect(self) -> PdfRect {
        PdfRect {
            x: self.origin_x,
            y: self.origin_y,
            width: self.sheet_width * self.scale,
            height: self.sheet_length * self.scale,
        }
    }

    fn rect_to_pdf(self, rect: Rect) -> PdfRect {
        PdfRect {
            x: self.origin_x + f64::from(rect.x) * self.scale,
            y: self.origin_y
                + (self.sheet_length - f64::from(rect.y) - f64::from(rect.length)) * self.scale,
            width: f64::from(rect.width) * self.scale,
            height: f64::from(rect.length) * self.scale,
        }
    }

    fn point_to_pdf(self, x: u32, y: u32) -> PdfPoint {
        PdfPoint {
            x: self.origin_x + f64::from(x) * self.scale,
            y: self.origin_y + (self.sheet_length - f64::from(y)) * self.scale,
        }
    }

    fn kerf_line_to_pdf_points(self, line: CutKerfLine) -> [PdfPoint; 2] {
        [
            self.point_to_pdf(line.start_x, line.start_y),
            self.point_to_pdf(line.end_x, line.end_y),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PdfRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PdfPoint {
    x: f64,
    y: f64,
}

fn add_filled_rect(
    content: &mut String,
    rect: PdfRect,
    fill: (f64, f64, f64),
    stroke: Option<(f64, f64, f64)>,
    stroke_width: f64,
) {
    let operator = if stroke.is_some() { "B" } else { "f" };
    let stroke_color = stroke.unwrap_or(fill);
    let _ = writeln!(
        content,
        "q {:.3} {:.3} {:.3} rg {:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} {:.2} {:.2} re {operator} Q",
        fill.0,
        fill.1,
        fill.2,
        stroke_color.0,
        stroke_color.1,
        stroke_color.2,
        stroke_width,
        rect.x,
        rect.y,
        rect.width,
        rect.height
    );
}

fn add_vertical_line(content: &mut String, x: f64, top_y: f64, bottom_y: f64) {
    add_colored_line(
        content,
        PdfPoint { x, y: bottom_y },
        PdfPoint { x, y: top_y },
        (0.70, 0.74, 0.78),
        0.30,
    );
}

fn add_colored_line(
    content: &mut String,
    start: PdfPoint,
    end: PdfPoint,
    color: (f64, f64, f64),
    width: f64,
) {
    let _ = writeln!(
        content,
        "q {:.3} {:.3} {:.3} RG {:.2} w {:.2} {:.2} m {:.2} {:.2} l S Q",
        color.0, color.1, color.2, width, start.x, start.y, end.x, end.y
    );
}

fn thin_pdf_kerf_rect_center_line(rect: PdfRect) -> Option<[PdfPoint; 2]> {
    if rect.width >= PDF_MIN_VISIBLE_KERF_LINE_WIDTH
        && rect.height >= PDF_MIN_VISIBLE_KERF_LINE_WIDTH
    {
        return None;
    }

    let center_x = rect.x + rect.width / 2.0;
    let center_y = rect.y + rect.height / 2.0;
    if rect.width <= rect.height {
        Some([
            PdfPoint {
                x: center_x,
                y: rect.y,
            },
            PdfPoint {
                x: center_x,
                y: rect.y + rect.height,
            },
        ])
    } else {
        Some([
            PdfPoint {
                x: rect.x,
                y: center_y,
            },
            PdfPoint {
                x: rect.x + rect.width,
                y: center_y,
            },
        ])
    }
}

fn add_text(content: &mut String, size: f64, x: f64, y: f64, text: &str, bold_hint: bool) {
    let rendering_mode = if bold_hint { "2 Tr 0.45 w" } else { "0 Tr" };
    let _ = writeln!(
        content,
        "BT /F1 {:.1} Tf {rendering_mode} {:.2} {:.2} Td ({}) Tj ET",
        size,
        x,
        y,
        escape_pdf_text(text)
    );
}

fn add_italic_text(content: &mut String, size: f64, x: f64, y: f64, text: &str) {
    let _ = writeln!(
        content,
        "BT /F2 {:.1} Tf 0 Tr {:.2} {:.2} Td ({}) Tj ET",
        size,
        x,
        y,
        escape_pdf_text(text)
    );
}

fn part_name(piece: &PlacedPiece, cut_labels: &HashMap<PieceId, &str>) -> String {
    cut_labels
        .get(&piece.cut_id)
        .filter(|label| !label.trim().is_empty())
        .map_or_else(String::new, |label| (*label).to_string())
}

fn escape_pdf_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());

    for character in text.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '(' => escaped.push_str("\\("),
            ')' => escaped.push_str("\\)"),
            '\n' | '\r' | '\t' => escaped.push(' '),
            character if character.is_ascii() && !character.is_control() => escaped.push(character),
            _ => escaped.push('?'),
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{CutPiece, LayoutKind, PatternDirection, PieceId},
        render::{Cut, CutOrientation, LeafKind, SliceNode},
    };

    #[test]
    fn pdf_export_contains_catalog_page_and_cut_list() {
        let solution = sample_solution();

        let pdf = export_solution_pdf_bytes(&solution, Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(text.contains("/Type /Catalog"));
        assert!(text.contains("/Type /Page"));
        assert!(text.contains("Freecut solution - Sheet 1 - Stock #1"));
        assert!(text.contains("Cut #1-1"));
        assert_eq!(text.matches("#1-1").count(), 2);
        assert!(text.contains("xref"));
        assert!(text.contains("%%EOF"));
    }

    #[test]
    fn pdf_export_reports_shared_margin_on_each_sheet() {
        let mut solution = sample_solution();
        solution.sheets.push(solution.sheets[0].clone());
        solution.part_margin = Some(
            crate::measurement::parse_length("9", Unit::Millimeter).expect("margin fixture parses"),
        );

        let pdf = export_solution_pdf_bytes(&solution, Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);
        let sheet_pages = text
            .split("\nstream\n")
            .filter_map(|page| page.split_once("\nendstream\n").map(|(content, _)| content))
            .filter(|content| content.contains("Freecut solution - Sheet"))
            .collect::<Vec<_>>();

        assert_eq!(sheet_pages.len(), solution.sheets.len());
        assert!(sheet_pages
            .iter()
            .all(|page| page.contains("shared saw-cut margin 9 mm per side")));
    }

    #[test]
    fn pdf_export_includes_part_labels_in_the_graphic_and_cut_list() {
        let solution = sample_solution();
        let cut_pieces = [CutPiece {
            id: PieceId(7),
            label: "Side panel".to_string(),
            width: 30,
            length: 40,
            quantity: 1,
            pattern: PatternDirection::None,
            can_rotate: false,
        }];

        let pdf = export_solution_pdf_bytes_with_labels(&solution, Unit::Millimeter, &cut_pieces);
        let text = String::from_utf8_lossy(&pdf);

        assert_eq!(text.matches("Side panel").count(), 2);
        assert!(text.contains("H-V ID"));
        assert!(text.contains("#1-1"));
        assert!(
            text.find("(H-V ID) Tj").expect("H-V ID header")
                < text.find("(Part) Tj").expect("Part header")
        );
        assert!(!text.contains(r"Side panel \(Cut #1-1\)"));
        assert!(text.contains("re W n"));
    }

    #[test]
    fn pdf_export_lists_leftovers_as_italicized_distinct_rows() {
        let mut solution = sample_solution();
        let mm = |value| {
            crate::measurement::length_from_whole_units(value, Unit::Millimeter)
                .expect("fixture fits")
        };
        solution.sheets[0].waste = vec![
            Rect {
                x: mm(10),
                y: mm(20),
                width: mm(30),
                length: mm(40),
            },
            Rect {
                x: mm(50),
                y: mm(60),
                width: mm(70),
                length: mm(80),
            },
        ];

        let pdf = export_solution_pdf_bytes(&solution, Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert!(text.contains("(Leftovers) Tj"));
        assert_eq!(text.matches("(1) Tj").count(), 1);
        assert_eq!(text.matches("(2) Tj").count(), 1);
        assert_eq!(text.matches("(Leftover 1) Tj").count(), 1);
        assert_eq!(text.matches("(Leftover 2) Tj").count(), 1);
        assert!(text.contains("BT /F2 8.0 Tf 0 Tr"));
        assert!(text.contains("/BaseFont /Helvetica-Oblique"));
        assert!(text.contains("(30) Tj"));
        assert!(text.contains("(40) Tj"));
    }

    #[test]
    fn pdf_cut_list_paginates_parts_and_leftovers_together() {
        let mut solution = sample_solution_with_piece_count(25);
        let width =
            crate::measurement::length_from_whole_units(12, Unit::Millimeter).expect("fixture");
        let length =
            crate::measurement::length_from_whole_units(14, Unit::Millimeter).expect("fixture");
        solution.sheets[0].waste.push(Rect {
            x: 0,
            y: 0,
            width,
            length,
        });

        let pdf = export_solution_pdf_bytes(&solution, Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert_eq!(text.matches("/Type /Page /Parent").count(), 3);
        assert!(text.contains(r"25 total cut\(s\) - table page 1 of 2"));
        assert!(text.contains(r"25 total cut\(s\) - table page 2 of 2"));
        assert!(text.contains("(Leftovers) Tj"));
        assert!(text.contains("(Leftover 1) Tj"));
    }

    #[test]
    fn pdf_cut_plan_orders_rough_then_chunk_local_finish_cuts() {
        let solution = margin_rough_then_finish_solution();
        let sheet = &solution.sheets[0];
        let display_labels = sheet_cut_display_labels(sheet);
        let labels = HashMap::from([(PieceId(7), "Side panel"), (PieceId(8), "Side panel")]);
        let steps = cut_plan_steps(sheet, &solution, &display_labels, &labels)
            .expect("guillotine sheet has a cut plan");

        assert_eq!(steps.len(), 9);
        assert_eq!(steps[0].stage, CutPlanStage::Rough);
        assert_eq!(steps[0].cut.offset(), 49 * 64_000);
        assert_eq!(steps[0].chunk_id, 1);
        assert!(steps[1..5]
            .iter()
            .all(|step| step.stage == CutPlanStage::Finish && step.chunk_id == 2));
        assert!(steps[5..]
            .iter()
            .all(|step| step.stage == CutPlanStage::Finish && step.chunk_id == 3));
        assert_eq!(
            steps[1..5]
                .iter()
                .map(|step| step.cut.offset())
                .collect::<Vec<_>>(),
            [8, 30, 8, 30].map(|value| value * 64_000).to_vec()
        );
        assert_eq!(
            steps[5..]
                .iter()
                .map(|step| step.cut.offset())
                .collect::<Vec<_>>(),
            [8, 30, 8, 30].map(|value| value * 64_000).to_vec()
        );
        assert_eq!(steps[5].cut.work_rect().x, 51 * 64_000);
        assert_eq!(steps[1].cut.orientation(), CutOrientation::Vertical);
        assert_eq!(steps[2].cut.orientation(), CutOrientation::Vertical);
        assert_eq!(steps[3].cut.orientation(), CutOrientation::Horizontal);
        assert_eq!(steps[4].cut.orientation(), CutOrientation::Horizontal);
        assert!(steps.iter().enumerate().all(|(index, step)| {
            let work_rect = step.cut.work_rect();
            let full_span = match step.cut.orientation() {
                CutOrientation::Vertical => work_rect.length,
                CutOrientation::Horizontal => work_rect.width,
            };
            step.values(index + 1, Unit::Millimeter)[5]
                == format_length(full_span, Unit::Millimeter)
        }));

        let pdf = export_solution_pdf_bytes_with_labels(
            &solution,
            Unit::Millimeter,
            &[
                CutPiece {
                    id: PieceId(7),
                    label: "Side panel".to_string(),
                    width: 30,
                    length: 30,
                    quantity: 1,
                    pattern: PatternDirection::None,
                    can_rotate: false,
                },
                CutPiece {
                    id: PieceId(8),
                    label: "Side panel".to_string(),
                    width: 30,
                    length: 30,
                    quantity: 1,
                    pattern: PatternDirection::None,
                    can_rotate: false,
                },
            ],
        );
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("Cut plan - Sheet 1"));
        assert!(text.contains("(Rough) Tj"));
        assert!(text.contains("(Finish) Tj"));
        assert!(text.contains("(Position \\(mm\\)) Tj"));
        assert!(text.contains("(Full span \\(mm\\)) Tj"));
        assert!(text.contains("(#1-1 Side panel) Tj"));
        assert!(text
            .contains(                        "rough cuts split chunks as evenly as possible (X first), then finishes go top-left to bottom-right"));
        assert_eq!(
            solution.sheets[0]
                .cutting_guide
                .as_ref()
                .expect("rough guide")
                .preorder_cuts()
                .count(),
            1
        );
    }

    #[test]
    fn pdf_cut_plan_finishes_only_after_largest_first_rough_pass() {
        let solution = multi_chunk_rough_then_finish_solution();
        let sheet = &solution.sheets[0];
        let display_labels = sheet_cut_display_labels(sheet);
        let labels = HashMap::from([
            (PieceId(7), "Part 1"),
            (PieceId(8), "Part 2"),
            (PieceId(9), "Part 3"),
            (PieceId(10), "Part 4"),
        ]);
        let steps = cut_plan_steps(sheet, &solution, &display_labels, &labels)
            .expect("guillotine sheet has a cut plan");

        assert_eq!(steps.len(), 19);
        assert!(steps[..3]
            .iter()
            .all(|step| step.stage == CutPlanStage::Rough));
        assert!(steps[3..]
            .iter()
            .all(|step| step.stage == CutPlanStage::Finish));
        assert_eq!(steps[1].chunk_id, 3);
        assert_eq!(steps[1].cut.work_rect().width, 72);
        assert_eq!(steps[2].chunk_id, 2);
        assert_eq!(steps[2].cut.work_rect().width, 46);
        assert_eq!(steps[1].cut.offset(), 28);
        assert_eq!(steps[1].cut.work_rect().x, 48);
        for (finish_index, expected_label) in
            ["#1-1 Part 1", "#1-2 Part 2", "#1-3 Part 3", "#1-4 Part 4"]
                .into_iter()
                .enumerate()
        {
            assert_eq!(
                steps[3 + finish_index * 4].part_label.as_deref(),
                Some(expected_label)
            );
        }
    }

    #[test]
    fn single_part_margin_plan_finishes_without_a_rough_cut() {
        let mut solution = margin_rough_then_finish_solution();
        {
            let sheet = &mut solution.sheets[0];
            let piece = sheet.placed_pieces[0].clone();
            sheet.placed_pieces = vec![piece.clone()];
            sheet.cutting_guide = Some(SliceNode::leaf(
                Rect {
                    x: 0,
                    y: 0,
                    width: sheet.width,
                    length: sheet.length,
                },
                LeafKind::CutPiece {
                    cut_id: piece.cut_id,
                    instance: piece.instance,
                },
            ));
        }

        let sheet = &solution.sheets[0];
        let display_labels = sheet_cut_display_labels(sheet);
        let steps = cut_plan_steps(sheet, &solution, &display_labels, &HashMap::new())
            .expect("guillotine sheet has a cut plan");

        assert_eq!(steps.len(), 4);
        assert!(steps.iter().all(|step| step.stage == CutPlanStage::Finish));
        assert!(steps.iter().all(|step| step.cut.kerf_width() == 2 * 64_000));
    }

    #[test]
    fn pdf_cut_plan_paginates_operations() {
        let stock_rect = Rect {
            x: 0,
            y: 0,
            width: 100,
            length: 100,
        };
        let cutting_guide = cut_chain(stock_rect, 27);
        let solution = Solution {
            layout: LayoutKind::Guillotine,
            sheets: vec![SolutionSheet {
                stock_id: PieceId(1),
                width: 100,
                length: 100,
                placed_pieces: Vec::new(),
                waste: Vec::new(),
                cutting_guide: Some(cutting_guide),
            }],
            fitness: None,
            kerf_width: 1,
            part_margin: None,
        };

        let pdf = export_solution_pdf_bytes(&solution, Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert_eq!(text.matches("/Type /Page /Parent").count(), 4);
        assert!(text.contains(r"27 step\(s\) - cuts follow the guillotine guide order"));
        assert!(text.contains("Positions are relative to the current chunk"));
        assert!(text.contains(r"table page 1 of 2"));
        assert!(text.contains(r"table page 2 of 2"));
    }

    #[test]
    fn graphic_uses_shared_top_left_cut_id_and_part_name_layout() {
        let solution = sample_solution();
        let sheet = &solution.sheets[0];
        let piece = &sheet.placed_pieces[0];
        let cut_labels = HashMap::from([(PieceId(7), "Side panel")]);
        let mut content = String::new();

        add_piece_labels(
            &mut content,
            PdfRect {
                x: 10.0,
                y: 20.0,
                width: 75.0,
                height: 100.0,
            },
            sheet,
            piece,
            "1-1",
            2.5,
            &cut_labels,
        );

        assert!(content.contains("(Cut #1-1) Tj"));
        assert!(content.contains("(Side panel) Tj"));
        assert!(content.contains("10.00 20.00 75.00 100.00 re W n"));
    }

    #[test]
    fn graphic_keeps_cut_id_visible_when_part_name_does_not_fit() {
        let solution = sample_solution();
        let mut sheet = solution.sheets[0].clone();
        let mut piece = solution.sheets[0].placed_pieces[0].clone();
        piece.instance = 2;
        piece.rect.width = 1;
        piece.rect.length = 1;
        sheet.placed_pieces[0] = piece.clone();
        let cut_labels = HashMap::from([(PieceId(7), "This is a very long part label")]);
        let mut content = String::new();

        add_piece_labels(
            &mut content,
            PdfRect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            &sheet,
            &piece,
            "1-1",
            1.0,
            &cut_labels,
        );

        assert!(content.contains("(Cut #1-1) Tj"));
        assert!(content.contains("(This is) Tj"));
        assert!(content.contains(".."));
    }

    #[test]
    fn cut_list_column_widths_follow_content_and_fit_the_page() {
        let solution = sample_solution();
        let piece = &solution.sheets[0].placed_pieces[0];
        let short_labels = HashMap::from([(PieceId(7), "Door")]);
        let row = CutListRow::Part {
            piece,
            display_label: "1-1",
        };
        let short_layout =
            cut_list_table_layout(std::slice::from_ref(&row), Unit::Millimeter, &short_labels);
        let long_label = "A very long panel name ".repeat(20);
        let long_labels = HashMap::from([(PieceId(7), long_label.as_str())]);
        let long_layout = cut_list_table_layout(&[row], Unit::Millimeter, &long_labels);

        assert!(short_layout.width < TABLE_WIDTH);
        assert!(long_layout.columns[1].width > short_layout.columns[1].width);
        assert!(long_layout.width <= TABLE_WIDTH);

        for layout in [&short_layout, &long_layout] {
            let mut next_x = TABLE_X;
            for column in &layout.columns {
                assert_eq!(column.x, next_x);
                next_x += column.width;
            }
            assert_eq!(layout.width, next_x - TABLE_X);
        }
    }

    #[test]
    fn cut_list_text_is_shortened_to_fit_its_cell() {
        let fitted = fit_cut_list_text("a very long part label", 60.0, 8.0);

        assert!(fitted.ends_with("..."));
        assert!(fitted.chars().count() <= 12);
        assert_eq!(fit_cut_list_text("rotated", 60.0, 8.0), "rotated");
    }

    #[test]
    fn pdf_export_labels_dimensions_with_selected_unit() {
        let mut solution = sample_solution();
        solution.sheets[0].width =
            crate::measurement::length_from_whole_units(100, Unit::Inch).expect("fixture fits");
        solution.sheets[0].length =
            crate::measurement::length_from_whole_units(80, Unit::Inch).expect("fixture fits");

        let pdf = export_solution_pdf_bytes(&solution, Unit::Inch);
        let text = String::from_utf8_lossy(&pdf);

        assert!(text.contains("Size 100 x 80 inch"));
        assert!(text.contains(r"X \(inch\)"));
        assert!(text.contains(r"Y \(inch\)"));
        assert!(text.contains(r"Width \(inch\)"));
        assert!(text.contains(r"Length \(inch\)"));
        assert!(text.contains("render coordinates in inch"));
    }

    #[test]
    fn pdf_export_creates_one_page_per_sheet_without_list_overflow() {
        let mut solution = sample_solution();
        solution.sheets.push(SolutionSheet {
            stock_id: PieceId(2),
            width: 50,
            length: 50,
            placed_pieces: Vec::new(),
            waste: Vec::new(),
            cutting_guide: None,
        });

        let pdf = export_solution_pdf_bytes(&solution, Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert_eq!(text.matches("/Type /Page /Parent").count(), 4);
        assert!(text.contains("Freecut solution - Sheet 2 - Stock #2"));
        assert!(text.contains("Cut list - Sheet 2 - Stock #2"));
        assert!(text.contains("No cuts on this sheet."));
    }

    #[test]
    fn pdf_export_uses_dedicated_table_pages_for_cut_lists() {
        let solution = sample_solution_with_piece_count(113);

        let pdf = export_solution_pdf_bytes(&solution, Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert_eq!(text.matches("/Type /Page /Parent").count(), 6);
        assert!(text.contains(r"113 total cut\(s\) - table page 1 of 5"));
        assert!(text.contains(r"113 total cut\(s\) - table page 5 of 5"));
        assert!(text.contains("Width"));
        assert!(text.contains("Length"));
        assert!(text.contains("Rotation"));
        let display_labels = sheet_cut_display_labels(&solution.sheets[0]);
        let last_label = display_labels.last().expect("piece display label");
        assert!(text.contains(&format!("Cut #{last_label}")));
        assert!(!text.contains("... 85 more"));
        assert!(!text.contains("continued on following page"));
    }

    #[test]
    fn pdf_export_does_not_draw_red_kerf_without_guillotine_guide() {
        let pdf = export_solution_pdf_bytes(&sample_solution(), Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert!(!text.contains("1.000 0.000 0.000 rg"));
        assert!(!text.contains("1.000 0.000 0.000 RG"));
    }

    #[test]
    fn pdf_export_draws_guillotine_guide_kerf_in_red() {
        let pdf =
            export_solution_pdf_bytes(&guillotine_solution_with_cutting_guide(), Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert!(text.contains("1.000 0.000 0.000 rg"));
    }

    #[test]
    fn seam_pdf_pages_use_red_base_for_uncovered_kerf_gaps() {
        let plain = sample_solution();
        let guided = guillotine_solution_with_cutting_guide();
        let nested = nested_solution_with_gap();

        assert_eq!(
            sheet_base_fill(&plain.sheets[0], plain.layout),
            (0.98, 0.98, 0.98)
        );
        assert_eq!(
            sheet_base_fill(&guided.sheets[0], guided.layout),
            PDF_KERF_COLOR
        );
        assert_eq!(
            sheet_base_fill(&nested.sheets[0], nested.layout),
            PDF_KERF_COLOR
        );
    }

    #[test]
    fn pdf_export_draws_nested_uncovered_kerf_gaps_in_red() {
        let pdf = export_solution_pdf_bytes(&nested_solution_with_gap(), Unit::Millimeter);
        let text = String::from_utf8_lossy(&pdf);

        assert!(text.contains("1.000 0.000 0.000 rg"));
    }

    #[test]
    fn pdf_export_draws_zero_kerf_guide_lines_in_red() {
        let pdf = export_solution_pdf_bytes(
            &guillotine_solution_with_zero_kerf_guide(),
            Unit::Millimeter,
        );
        let text = String::from_utf8_lossy(&pdf);

        assert!(text.contains("1.000 0.000 0.000 RG"));
    }

    #[test]
    fn thin_pdf_kerf_rects_get_visible_center_lines() {
        let vertical = thin_pdf_kerf_rect_center_line(PdfRect {
            x: 10.0,
            y: 20.0,
            width: 0.5,
            height: 30.0,
        })
        .expect("thin vertical kerf gets a line");
        assert_eq!(vertical[0].x, vertical[1].x);
        assert_eq!(vertical[0].y, 20.0);
        assert_eq!(vertical[1].y, 50.0);

        let horizontal = thin_pdf_kerf_rect_center_line(PdfRect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 0.5,
        })
        .expect("thin horizontal kerf gets a line");
        assert_eq!(horizontal[0].y, horizontal[1].y);
        assert_eq!(horizontal[0].x, 10.0);
        assert_eq!(horizontal[1].x, 40.0);

        assert!(thin_pdf_kerf_rect_center_line(PdfRect {
            x: 10.0,
            y: 20.0,
            width: PDF_MIN_VISIBLE_KERF_LINE_WIDTH,
            height: PDF_MIN_VISIBLE_KERF_LINE_WIDTH,
        })
        .is_none());
    }

    #[test]
    fn pdf_transform_maps_render_top_left_to_pdf_bottom_left() {
        let mut solution = sample_solution();
        let sheet = solution.sheets.remove(0);
        let transform =
            SheetPdfTransform::new(&sheet, LAYOUT_DRAWING_AREA).expect("valid transform");

        let pdf_rect = transform.rect_to_pdf(Rect {
            x: 10,
            y: 20,
            width: 30,
            length: 40,
        });

        assert_eq!(pdf_rect.x, transform.origin_x + 10.0 * transform.scale);
        assert_eq!(pdf_rect.width, 30.0 * transform.scale);
        assert_eq!(pdf_rect.height, 40.0 * transform.scale);
        assert_eq!(
            pdf_rect.y,
            transform.origin_y + (f64::from(sheet.length) - 20.0 - 40.0) * transform.scale
        );
    }

    #[test]
    fn pdf_text_escaping_masks_pdf_control_characters() {
        assert_eq!(escape_pdf_text(r#"a(b)c\d"#), r#"a\(b\)c\\d"#);
        assert_eq!(escape_pdf_text("ä\n"), "? ");
    }

    #[test]
    fn pdf_export_writes_file() {
        let path = std::env::temp_dir().join(format!(
            "freecut-export-{}-{PAGE_WIDTH:.0}.pdf",
            std::process::id(),
        ));

        export_solution_pdf_file(&path, &sample_solution(), Unit::Millimeter).expect("write pdf");
        let bytes = std::fs::read(&path).expect("read pdf");
        std::fs::remove_file(path).expect("remove pdf fixture");

        assert!(bytes.starts_with(b"%PDF-1.4"));
    }

    fn sample_solution() -> Solution {
        sample_solution_with_piece_count(1)
    }

    fn sample_solution_with_piece_count(piece_count: usize) -> Solution {
        Solution {
            layout: LayoutKind::Guillotine,
            sheets: vec![SolutionSheet {
                stock_id: PieceId(1),
                width: 100,
                length: 80,
                placed_pieces: (0..piece_count)
                    .map(|index| PlacedPiece {
                        cut_id: PieceId(7),
                        instance: index as u32,
                        rect: Rect {
                            x: 10,
                            y: 20,
                            width: 30,
                            length: 40,
                        },
                        pattern: PatternDirection::None,
                        rotated: false,
                    })
                    .collect(),
                waste: vec![Rect {
                    x: 40,
                    y: 0,
                    width: 60,
                    length: 80,
                }],
                cutting_guide: None,
            }],
            fitness: Some(0.8),
            kerf_width: 0,
            part_margin: None,
        }
    }

    fn margin_rough_then_finish_solution() -> Solution {
        let millimeter = 64_000;
        let stock_rect = Rect {
            x: 0,
            y: 0,
            width: 100 * millimeter,
            length: 60 * millimeter,
        };
        let first_panel = Rect {
            width: 49 * millimeter,
            ..stock_rect
        };
        let second_panel = Rect {
            x: 51 * millimeter,
            width: 49 * millimeter,
            ..stock_rect
        };
        let rough_cut = Cut::new(
            stock_rect,
            CutOrientation::Vertical,
            49 * millimeter,
            2 * millimeter,
        )
        .expect("rough cut is valid");

        Solution {
            layout: LayoutKind::Guillotine,
            sheets: vec![SolutionSheet {
                stock_id: PieceId(1),
                width: stock_rect.width,
                length: stock_rect.length,
                placed_pieces: vec![
                    placed_piece(
                        PieceId(7),
                        0,
                        10 * millimeter,
                        10 * millimeter,
                        30 * millimeter,
                        30 * millimeter,
                    ),
                    placed_piece(
                        PieceId(8),
                        0,
                        61 * millimeter,
                        10 * millimeter,
                        30 * millimeter,
                        30 * millimeter,
                    ),
                ],
                waste: Vec::new(),
                cutting_guide: Some(SliceNode::cut(
                    rough_cut,
                    SliceNode::leaf(
                        first_panel,
                        LeafKind::CutPiece {
                            cut_id: PieceId(7),
                            instance: 0,
                        },
                    ),
                    SliceNode::leaf(
                        second_panel,
                        LeafKind::CutPiece {
                            cut_id: PieceId(8),
                            instance: 0,
                        },
                    ),
                )),
            }],
            fitness: None,
            kerf_width: 2 * millimeter,
            part_margin: Some(10 * millimeter),
        }
    }

    fn multi_chunk_rough_then_finish_solution() -> Solution {
        let stock_rect = Rect {
            x: 0,
            y: 0,
            width: 120,
            length: 40,
        };
        let left_panel = Rect {
            width: 46,
            ..stock_rect
        };
        let right_panel = Rect {
            x: 48,
            width: 72,
            ..stock_rect
        };
        let root_cut =
            Cut::new(stock_rect, CutOrientation::Vertical, 46, 2).expect("root cut is valid");
        let left_cut =
            Cut::new(left_panel, CutOrientation::Vertical, 21, 2).expect("left cut is valid");
        let right_cut =
            Cut::new(right_panel, CutOrientation::Vertical, 28, 2).expect("right cut is valid");
        let pieces = [(7, 5), (8, 30), (9, 55), (10, 90)]
            .into_iter()
            .map(|(id, x)| placed_piece(PieceId(id), 0, x, 10, 10, 10))
            .collect();

        Solution {
            layout: LayoutKind::Guillotine,
            sheets: vec![SolutionSheet {
                stock_id: PieceId(1),
                width: stock_rect.width,
                length: stock_rect.length,
                placed_pieces: pieces,
                waste: Vec::new(),
                cutting_guide: Some(SliceNode::cut(
                    root_cut,
                    SliceNode::cut(
                        left_cut,
                        SliceNode::leaf(
                            Rect {
                                width: 21,
                                ..left_panel
                            },
                            LeafKind::CutPiece {
                                cut_id: PieceId(7),
                                instance: 0,
                            },
                        ),
                        SliceNode::leaf(
                            Rect {
                                x: 23,
                                width: 23,
                                ..left_panel
                            },
                            LeafKind::CutPiece {
                                cut_id: PieceId(8),
                                instance: 0,
                            },
                        ),
                    ),
                    SliceNode::cut(
                        right_cut,
                        SliceNode::leaf(
                            Rect {
                                width: 28,
                                ..right_panel
                            },
                            LeafKind::CutPiece {
                                cut_id: PieceId(9),
                                instance: 0,
                            },
                        ),
                        SliceNode::leaf(
                            Rect {
                                x: 78,
                                width: 42,
                                ..right_panel
                            },
                            LeafKind::CutPiece {
                                cut_id: PieceId(10),
                                instance: 0,
                            },
                        ),
                    ),
                )),
            }],
            fitness: None,
            kerf_width: 2,
            part_margin: Some(2),
        }
    }

    fn cut_chain(panel: Rect, remaining_cuts: usize) -> SliceNode {
        if remaining_cuts == 0 {
            return SliceNode::leaf(panel, LeafKind::Waste);
        }

        let cut = Cut::new(panel, CutOrientation::Vertical, 1, 1)
            .expect("each chain panel can fit another cut");
        let first = Rect { width: 1, ..panel };
        let second = Rect {
            x: panel.x + 2,
            width: panel.width - 2,
            ..panel
        };
        SliceNode::cut(
            cut,
            SliceNode::leaf(first, LeafKind::Waste),
            cut_chain(second, remaining_cuts - 1),
        )
    }

    fn guillotine_solution_with_cutting_guide() -> Solution {
        let cut = Cut::new(
            Rect {
                x: 0,
                y: 0,
                width: 100,
                length: 80,
            },
            CutOrientation::Vertical,
            40,
            2,
        )
        .expect("valid cut");

        Solution {
            layout: LayoutKind::Guillotine,
            sheets: vec![SolutionSheet {
                stock_id: PieceId(1),
                width: 100,
                length: 80,
                placed_pieces: vec![placed_piece(PieceId(7), 0, 0, 0, 40, 80)],
                waste: vec![Rect {
                    x: 42,
                    y: 0,
                    width: 58,
                    length: 80,
                }],
                cutting_guide: Some(SliceNode::cut(
                    cut,
                    SliceNode::leaf(
                        Rect {
                            x: 0,
                            y: 0,
                            width: 40,
                            length: 80,
                        },
                        LeafKind::CutPiece {
                            cut_id: PieceId(7),
                            instance: 0,
                        },
                    ),
                    SliceNode::leaf(
                        Rect {
                            x: 42,
                            y: 0,
                            width: 58,
                            length: 80,
                        },
                        LeafKind::Waste,
                    ),
                )),
            }],
            fitness: Some(0.8),
            kerf_width: 2,
            part_margin: None,
        }
    }

    fn guillotine_solution_with_zero_kerf_guide() -> Solution {
        let cut = Cut::new(
            Rect {
                x: 0,
                y: 0,
                width: 100,
                length: 80,
            },
            CutOrientation::Horizontal,
            40,
            0,
        )
        .expect("valid zero-kerf cut");

        Solution {
            layout: LayoutKind::Guillotine,
            sheets: vec![SolutionSheet {
                stock_id: PieceId(1),
                width: 100,
                length: 80,
                placed_pieces: vec![placed_piece(PieceId(7), 0, 0, 0, 100, 40)],
                waste: vec![Rect {
                    x: 0,
                    y: 40,
                    width: 100,
                    length: 40,
                }],
                cutting_guide: Some(SliceNode::cut(
                    cut,
                    SliceNode::leaf(
                        Rect {
                            x: 0,
                            y: 0,
                            width: 100,
                            length: 40,
                        },
                        LeafKind::CutPiece {
                            cut_id: PieceId(7),
                            instance: 0,
                        },
                    ),
                    SliceNode::leaf(
                        Rect {
                            x: 0,
                            y: 40,
                            width: 100,
                            length: 40,
                        },
                        LeafKind::Waste,
                    ),
                )),
            }],
            fitness: Some(0.8),
            kerf_width: 0,
            part_margin: None,
        }
    }

    fn nested_solution_with_gap() -> Solution {
        Solution {
            layout: LayoutKind::Nested,
            sheets: vec![SolutionSheet {
                stock_id: PieceId(1),
                width: 10,
                length: 6,
                placed_pieces: vec![
                    placed_piece(PieceId(7), 0, 0, 0, 4, 6),
                    placed_piece(PieceId(8), 0, 6, 0, 4, 6),
                ],
                waste: Vec::new(),
                cutting_guide: None,
            }],
            fitness: Some(0.8),
            kerf_width: 0,
            part_margin: None,
        }
    }

    fn placed_piece(
        cut_id: PieceId,
        instance: u32,
        x: u32,
        y: u32,
        width: u32,
        length: u32,
    ) -> PlacedPiece {
        PlacedPiece {
            cut_id,
            instance,
            rect: Rect {
                x,
                y,
                width,
                length,
            },
            pattern: PatternDirection::None,
            rotated: false,
        }
    }
}
