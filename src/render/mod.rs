//! Shared solution/render model.
//!
//! GUI preview, PDF export, and later SVG/PNG export should consume this representation.

use crate::domain::{LayoutKind, PatternDirection, PieceId};

#[derive(Debug, Clone, PartialEq)]
pub struct Solution {
    pub layout: LayoutKind,
    pub sheets: Vec<SolutionSheet>,
    pub fitness: Option<f64>,
    pub kerf_width: u32,
    /// Applied margin on each side of a saw cut in geometry ticks, if enabled.
    pub part_margin: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolutionSheet {
    pub stock_id: PieceId,
    pub width: u32,
    pub length: u32,
    pub placed_pieces: Vec<PlacedPiece>,
    pub waste: Vec<Rect>,
    pub cutting_guide: Option<SliceNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedPiece {
    pub cut_id: PieceId,
    pub instance: u32,
    pub rect: Rect,
    pub pattern: PatternDirection,
    pub rotated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PieceGraphicLabel {
    pub text: String,
    pub x: f64,
    pub top: f64,
    pub font_size: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LeftoverGraphicLabel {
    pub rect: Rect,
    pub number: usize,
    pub text: String,
    pub x: f64,
    pub top: f64,
    pub font_size: f64,
}

const SHEET_GRAPHIC_FONT_SIZE_RATIO: f64 = 0.0175;

#[must_use]
pub fn sheet_cut_display_labels(sheet: &SolutionSheet) -> Vec<String> {
    let mut piece_order = (0..sheet.placed_pieces.len()).collect::<Vec<_>>();
    piece_order.sort_by_key(|&index| {
        let piece = &sheet.placed_pieces[index];
        (
            piece.rect.y,
            piece.rect.x,
            piece.rect.length,
            piece.rect.width,
            piece.cut_id.0,
            piece.instance,
        )
    });

    let mut labels = vec![String::new(); piece_order.len()];
    let mut horizontal_number = 0;
    let mut vertical_number = 0;
    let mut previous_y = None;
    for index in piece_order {
        let y = sheet.placed_pieces[index].rect.y;
        if previous_y != Some(y) {
            horizontal_number += 1;
            vertical_number = 1;
            previous_y = Some(y);
        } else {
            vertical_number += 1;
        }
        labels[index] = format!("{horizontal_number}-{vertical_number}");
    }

    labels
}

impl PlacedPiece {
    #[must_use]
    pub fn cut_instance_label(&self) -> String {
        format!("#{}-{}", self.cut_id.0, self.instance + 1)
    }
}

#[must_use]
pub fn piece_graphic_labels(
    sheet: &SolutionSheet,
    piece: &PlacedPiece,
    display_label: &str,
    part_name: Option<&str>,
) -> Vec<PieceGraphicLabel> {
    let height = f64::from(piece.rect.length);
    let cut_id = format!("Cut #{display_label}");
    let Some(metrics) = graphic_label_metrics(sheet, piece.rect, &cut_id) else {
        return Vec::new();
    };
    let id_height = metrics.font_size * 1.25;
    let mut labels = vec![PieceGraphicLabel {
        text: cut_id,
        x: metrics.inset_x,
        top: metrics.inset_y,
        font_size: metrics.font_size,
    }];

    let Some(part_name) = part_name.filter(|name| !name.trim().is_empty()) else {
        return labels;
    };

    let name_top = metrics.inset_y + id_height + metrics.font_size * 0.25;
    let name_height = (height - metrics.inset_y - name_top).max(0.0);
    let name_font_size = metrics.font_size;
    let lines = wrap_graphic_label(
        part_name,
        metrics.available_width,
        name_height,
        name_font_size,
    );
    let line_height = name_font_size * 1.25;
    let mut line_span = 0.0;
    for _ in lines.iter().skip(1) {
        line_span += line_height;
    }
    let first_line_top = name_top + (name_height - line_span - line_height) / 2.0;
    let mut top = first_line_top;
    for text in lines {
        labels.push(PieceGraphicLabel {
            text,
            x: metrics.inset_x,
            top,
            font_size: name_font_size,
        });
        top += line_height;
    }

    labels
}

#[must_use]
pub fn leftover_table_label(number: usize) -> String {
    format!("Leftover {number}")
}

#[must_use]
pub fn leftover_graphic_labels(sheet: &SolutionSheet) -> Vec<LeftoverGraphicLabel> {
    sheet
        .waste
        .iter()
        .copied()
        .enumerate()
        .map(|(index, rect)| {
            let number = index + 1;
            let text = number.to_string();
            let Some(metrics) = graphic_label_metrics(sheet, rect, &text) else {
                return LeftoverGraphicLabel {
                    rect,
                    number,
                    text,
                    x: 0.0,
                    top: 0.0,
                    font_size: 0.0,
                };
            };

            LeftoverGraphicLabel {
                rect,
                number,
                text,
                x: metrics.inset_x,
                top: metrics.inset_y,
                font_size: metrics.font_size,
            }
        })
        .collect()
}

struct GraphicLabelMetrics {
    inset_x: f64,
    inset_y: f64,
    available_width: f64,
    font_size: f64,
}

fn graphic_label_metrics(
    sheet: &SolutionSheet,
    rect: Rect,
    text: &str,
) -> Option<GraphicLabelMetrics> {
    let width = f64::from(rect.width);
    let height = f64::from(rect.length);
    let target_font_size = f64::from(sheet.width.min(sheet.length)) * SHEET_GRAPHIC_FONT_SIZE_RATIO;
    if width <= 0.0 || height <= 0.0 || target_font_size <= 0.0 {
        return None;
    }

    let inset_x = width * 0.02;
    let inset_y = height * 0.02;
    let available_width = width - inset_x * 2.0;
    let available_height = height - inset_y * 2.0;

    Some(GraphicLabelMetrics {
        inset_x,
        inset_y,
        available_width,
        font_size: target_font_size
            .min(available_height * 0.75)
            .min(available_width / estimated_text_width(text, 1.0)),
    })
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "text lengths bound label layout capacities"
)]
fn wrap_graphic_label(
    label: &str,
    available_width: f64,
    available_height: f64,
    font_size: f64,
) -> Vec<String> {
    let character_width = font_size * 0.6;
    let line_height = font_size * 1.25;
    let text_length = label.chars().count();
    let max_characters_per_line = ((available_width / character_width)
        .floor()
        .min(text_length as f64)) as usize;
    let max_lines = ((available_height / line_height)
        .floor()
        .min(text_length as f64)) as usize;
    if max_characters_per_line == 0 || max_lines == 0 {
        return Vec::new();
    }

    let mut lines = Vec::new();
    let mut current_line = String::new();
    for word in label.split_whitespace() {
        let word_length = word.chars().count();
        let current_length = current_line.chars().count();
        if !current_line.is_empty() && current_length + 1 + word_length <= max_characters_per_line {
            current_line.push(' ');
            current_line.push_str(word);
            continue;
        }

        if !current_line.is_empty() {
            lines.push(std::mem::take(&mut current_line));
        }

        let word_characters = word.chars().collect::<Vec<_>>();
        let mut chunk = String::new();
        let mut word_offset = 0;
        while word_offset < word_characters.len() {
            let remaining = word_characters.len() - word_offset;
            let mut chunk_length = remaining.min(max_characters_per_line);
            if max_characters_per_line > 1
                && remaining > max_characters_per_line
                && remaining - max_characters_per_line == 1
            {
                chunk_length -= 1;
            }
            for character in &word_characters[word_offset..word_offset + chunk_length] {
                chunk.push(*character);
            }
            word_offset += chunk_length;
            if word_offset < word_characters.len() {
                lines.push(std::mem::take(&mut chunk));
            }
        }
        current_line = chunk;
    }
    if !current_line.is_empty() {
        lines.push(current_line);
    }

    if lines.len() > max_lines {
        lines.truncate(max_lines);
        let ellipsis = ".".repeat((max_characters_per_line / 3).clamp(1, 3));
        let last_line = lines.last_mut().expect("truncated lines are non-empty");
        while last_line.chars().count() + ellipsis.len() > max_characters_per_line {
            last_line.pop();
        }
        last_line.push_str(&ellipsis);
    }

    lines
}

fn estimated_text_width(text: &str, font_size: f64) -> f64 {
    text.chars().fold(0.0, |width, _| width + font_size * 0.6)
}

#[must_use]
pub fn solution_sheet_uses_kerf_base(sheet: &SolutionSheet, layout: LayoutKind) -> bool {
    layout == LayoutKind::Nested
        || (layout == LayoutKind::Guillotine && sheet.cutting_guide.is_some())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub length: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutOrientation {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutEdge {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    work_rect: Rect,
    orientation: CutOrientation,
    offset: u32,
    kerf_width: u32,
    clipped_kerf_width: u32,
    edge: Option<CutEdge>,
}

impl Cut {
    #[must_use]
    pub fn new(
        work_rect: Rect,
        orientation: CutOrientation,
        offset: u32,
        kerf_width: u32,
    ) -> Option<Self> {
        let span = match orientation {
            CutOrientation::Horizontal => work_rect.length,
            CutOrientation::Vertical => work_rect.width,
        };
        let kerf_end = offset.checked_add(kerf_width)?;

        if work_rect.width == 0 || work_rect.length == 0 || offset == 0 || kerf_end >= span {
            return None;
        }

        Some(Self {
            work_rect,
            orientation,
            offset,
            kerf_width,
            clipped_kerf_width: kerf_width,
            edge: None,
        })
    }

    #[must_use]
    pub fn edge_trim(
        work_rect: Rect,
        orientation: CutOrientation,
        edge: CutEdge,
        clipped_kerf_width: u32,
        kerf_width: u32,
    ) -> Option<Self> {
        let span = match orientation {
            CutOrientation::Horizontal => work_rect.length,
            CutOrientation::Vertical => work_rect.width,
        };

        if work_rect.width == 0
            || work_rect.length == 0
            || clipped_kerf_width == 0
            || clipped_kerf_width > kerf_width
            || clipped_kerf_width >= span
        {
            return None;
        }

        let offset = match edge {
            CutEdge::Start => 0,
            CutEdge::End => span - clipped_kerf_width,
        };

        Some(Self {
            work_rect,
            orientation,
            offset,
            kerf_width,
            clipped_kerf_width,
            edge: Some(edge),
        })
    }

    #[must_use]
    pub fn work_rect(&self) -> Rect {
        self.work_rect
    }

    #[must_use]
    pub fn orientation(&self) -> CutOrientation {
        self.orientation
    }

    #[must_use]
    pub fn offset(&self) -> u32 {
        self.offset
    }

    #[must_use]
    pub fn kerf_width(&self) -> u32 {
        self.kerf_width
    }

    #[must_use]
    pub fn clipped_kerf_width(&self) -> u32 {
        self.clipped_kerf_width
    }

    #[must_use]
    pub fn edge(&self) -> Option<CutEdge> {
        self.edge
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SliceNode {
    Cut {
        cut: Cut,
        first: Box<SliceNode>,
        second: Box<SliceNode>,
    },
    EdgeCut {
        cut: Cut,
        remaining: Box<SliceNode>,
    },
    Leaf {
        rect: Rect,
        kind: LeafKind,
    },
}

impl SliceNode {
    #[must_use]
    pub fn cut(cut: Cut, first: SliceNode, second: SliceNode) -> Self {
        Self::Cut {
            cut,
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    #[must_use]
    pub fn edge_cut(cut: Cut, remaining: SliceNode) -> Self {
        Self::EdgeCut {
            cut,
            remaining: Box::new(remaining),
        }
    }

    #[must_use]
    pub fn leaf(rect: Rect, kind: LeafKind) -> Self {
        Self::Leaf { rect, kind }
    }

    #[must_use]
    pub fn preorder_cuts(&self) -> PreorderCuts<'_> {
        PreorderCuts { stack: vec![self] }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafKind {
    CutPiece { cut_id: PieceId, instance: u32 },
    Waste,
}

pub struct PreorderCuts<'a> {
    stack: Vec<&'a SliceNode>,
}

impl<'a> Iterator for PreorderCuts<'a> {
    type Item = &'a Cut;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some(node) = self.stack.pop() {
            match node {
                SliceNode::Cut { cut, first, second } => {
                    self.stack.push(second);
                    self.stack.push(first);
                    return Some(cut);
                }
                SliceNode::EdgeCut { cut, remaining } => {
                    self.stack.push(remaining);
                    return Some(cut);
                }
                SliceNode::Leaf { .. } => {}
            }
        }

        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutKerfGeometry {
    KerfRect(Rect),
    ZeroKerfLine(CutKerfLine),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutKerfLine {
    pub start_x: u32,
    pub start_y: u32,
    pub end_x: u32,
    pub end_y: u32,
}

#[must_use]
pub fn solution_sheet_kerf_geometries(
    sheet: &SolutionSheet,
    layout: LayoutKind,
) -> Vec<CutKerfGeometry> {
    match layout {
        LayoutKind::Guillotine => sheet
            .cutting_guide
            .as_ref()
            .map(|guide| guide.preorder_cuts().map(cut_kerf_geometry).collect())
            .unwrap_or_default(),
        LayoutKind::Nested => nested_kerf_geometries(sheet),
    }
}

#[must_use]
pub fn cut_kerf_geometry(cut: &Cut) -> CutKerfGeometry {
    let work_rect = cut.work_rect();
    let kerf_width = cut.clipped_kerf_width();

    match (cut.orientation(), kerf_width) {
        (CutOrientation::Horizontal, 0) => {
            let y = work_rect.y + cut.offset();
            CutKerfGeometry::ZeroKerfLine(CutKerfLine {
                start_x: work_rect.x,
                start_y: y,
                end_x: work_rect.x + work_rect.width,
                end_y: y,
            })
        }
        (CutOrientation::Vertical, 0) => {
            let x = work_rect.x + cut.offset();
            CutKerfGeometry::ZeroKerfLine(CutKerfLine {
                start_x: x,
                start_y: work_rect.y,
                end_x: x,
                end_y: work_rect.y + work_rect.length,
            })
        }
        (CutOrientation::Horizontal, kerf_width) => CutKerfGeometry::KerfRect(Rect {
            x: work_rect.x,
            y: work_rect.y + cut.offset(),
            width: work_rect.width,
            length: kerf_width,
        }),
        (CutOrientation::Vertical, kerf_width) => CutKerfGeometry::KerfRect(Rect {
            x: work_rect.x + cut.offset(),
            y: work_rect.y,
            width: kerf_width,
            length: work_rect.length,
        }),
    }
}

fn nested_kerf_geometries(sheet: &SolutionSheet) -> Vec<CutKerfGeometry> {
    sheet_uncovered_rects(sheet)
        .into_iter()
        .map(CutKerfGeometry::KerfRect)
        .collect()
}

fn sheet_uncovered_rects(sheet: &SolutionSheet) -> Vec<Rect> {
    let mut remaining = vec![Rect {
        x: 0,
        y: 0,
        width: sheet.width,
        length: sheet.length,
    }];

    for occupied in sheet
        .placed_pieces
        .iter()
        .map(|piece| piece.rect)
        .chain(sheet.waste.iter().copied())
    {
        remaining = remaining
            .into_iter()
            .flat_map(|rect| subtract_rect(rect, occupied))
            .collect();
    }

    remaining
}

pub(crate) fn subtract_rect(rect: Rect, occupied: Rect) -> Vec<Rect> {
    if !rects_intersect(rect, occupied) {
        return vec![rect];
    }

    let rect_right = rect.x + rect.width;
    let rect_bottom = rect.y + rect.length;
    let occupied_right = occupied.x + occupied.width;
    let occupied_bottom = occupied.y + occupied.length;
    let intersection_left = rect.x.max(occupied.x);
    let intersection_top = rect.y.max(occupied.y);
    let intersection_right = rect_right.min(occupied_right);
    let intersection_bottom = rect_bottom.min(occupied_bottom);

    let mut remaining = Vec::new();

    if intersection_top > rect.y {
        remaining.push(Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            length: intersection_top - rect.y,
        });
    }

    if intersection_bottom < rect_bottom {
        remaining.push(Rect {
            x: rect.x,
            y: intersection_bottom,
            width: rect.width,
            length: rect_bottom - intersection_bottom,
        });
    }

    if intersection_left > rect.x {
        remaining.push(Rect {
            x: rect.x,
            y: intersection_top,
            width: intersection_left - rect.x,
            length: intersection_bottom - intersection_top,
        });
    }

    if intersection_right < rect_right {
        remaining.push(Rect {
            x: intersection_right,
            y: intersection_top,
            width: rect_right - intersection_right,
            length: intersection_bottom - intersection_top,
        });
    }

    remaining
}

pub(crate) fn rects_intersect(left: Rect, right: Rect) -> bool {
    left.x < right.x + right.width
        && left.x + left.width > right.x
        && left.y < right.y + right.length
        && left.y + left.length > right.y
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(width: u32, length: u32) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width,
            length,
        }
    }

    fn piece(width: u32, length: u32) -> PlacedPiece {
        PlacedPiece {
            cut_id: PieceId(7),
            instance: 0,
            rect: rect(width, length),
            pattern: PatternDirection::None,
            rotated: false,
        }
    }

    #[test]
    fn sheet_cut_display_labels_number_rows_then_slices_and_reset_per_sheet() {
        let mut sheet = solution_sheet(200, 200);
        let mut pieces = vec![piece(20, 20), piece(30, 30), piece(40, 40), piece(50, 50)];
        pieces[0].rect.x = 100;
        pieces[0].rect.y = 50;
        pieces[1].rect.x = 0;
        pieces[1].rect.y = 0;
        pieces[2].rect.x = 50;
        pieces[2].rect.y = 50;
        pieces[3].rect.x = 0;
        pieces[3].rect.y = 100;
        sheet.placed_pieces = pieces;

        assert_eq!(
            sheet_cut_display_labels(&sheet),
            ["2-2", "1-1", "2-1", "3-1"]
        );

        let mut next_sheet = solution_sheet(200, 200);
        next_sheet.placed_pieces = vec![piece(20, 20)];
        assert_eq!(sheet_cut_display_labels(&next_sheet), ["1-1"]);
    }

    #[test]
    fn graphic_labels_use_sheet_cut_number_and_wrap_part_names_to_piece_bounds() {
        let sheet = solution_sheet(200, 400);
        let piece = piece(10, 100);
        let labels = piece_graphic_labels(&sheet, &piece, "1-1", Some("Side panel label"));

        assert_eq!(piece.cut_instance_label(), "#7-1");
        assert_eq!(labels[0].text, "Cut #1-1");
        assert_eq!(
            labels
                .iter()
                .skip(1)
                .map(|label| label.text.as_str())
                .collect::<Vec<_>>(),
            ["Side", "panel", "label"]
        );
        assert!(labels.iter().all(|label| {
            label.x >= 0.0
                && label.top >= 0.0
                && label.top + label.font_size * 1.25 <= f64::from(piece.rect.length)
        }));
    }

    #[test]
    fn graphic_label_sizes_are_consistent_unless_the_piece_requires_shrinking() {
        let sheet = solution_sheet(100, 80);
        let large_labels = piece_graphic_labels(&sheet, &piece(50, 40), "1-1", Some("Large"));
        let small_labels = piece_graphic_labels(&sheet, &piece(30, 20), "1-2", Some("Small"));
        assert_eq!(large_labels[0].font_size, small_labels[0].font_size);
        assert_eq!(large_labels[0].font_size, large_labels[1].font_size);
        assert_eq!(small_labels[0].font_size, small_labels[1].font_size);

        let tiny_labels = piece_graphic_labels(&sheet, &piece(1, 1), "1-3", Some("Tiny"));
        assert!(tiny_labels[0].font_size < large_labels[0].font_size);
        assert_eq!(tiny_labels[0].font_size, tiny_labels[1].font_size);
    }

    #[test]
    fn graphic_labels_truncate_long_names_to_fit_piece_bounds() {
        let sheet = solution_sheet(200, 200);
        let large_piece = piece(100, 100);
        let labels = piece_graphic_labels(&sheet, &large_piece, "1-1", Some(&"A".repeat(2_000)));
        assert!(labels.len() <= 21);
        assert!(labels.last().unwrap().text.ends_with("..."));

        let tiny_piece = piece(1, 1);
        let labels = piece_graphic_labels(
            &sheet,
            &tiny_piece,
            "1-2",
            Some("This is a very long part label"),
        );
        assert_eq!(labels.len(), 3);
        assert_eq!(labels[0].text, "Cut #1-2");
        assert!(labels.last().unwrap().text.ends_with(".."));
    }

    #[test]
    fn leftover_graphic_labels_are_numbered_and_fit_their_rectangles() {
        let mut sheet = solution_sheet(200, 400);
        sheet.waste = vec![rect(100, 80), rect(20, 10)];

        let labels = leftover_graphic_labels(&sheet);

        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].number, 1);
        assert_eq!(labels[0].text, "1");
        assert_eq!(labels[0].rect, sheet.waste[0]);
        assert_eq!(labels[1].number, 2);
        assert_eq!(labels[1].text, "2");
        assert_eq!(labels[1].rect, sheet.waste[1]);
        for label in labels {
            assert!(label.font_size > 0.0);
            assert!(label.x >= 0.0);
            assert!(label.top >= 0.0);
            assert!(
                label.x + estimated_text_width(&label.text, label.font_size)
                    <= f64::from(label.rect.width)
            );
            assert!(label.top + label.font_size * 1.25 <= f64::from(label.rect.length));
        }
    }

    #[test]
    fn cut_requires_a_real_split_inside_the_work_rect() {
        let work_rect = rect(100, 50);

        assert!(Cut::new(work_rect, CutOrientation::Vertical, 40, 3).is_some());
        assert!(Cut::new(work_rect, CutOrientation::Horizontal, 20, 0).is_some());

        assert_eq!(Cut::new(work_rect, CutOrientation::Vertical, 0, 3), None);
        assert_eq!(Cut::new(work_rect, CutOrientation::Vertical, 97, 3), None);
        assert_eq!(Cut::new(work_rect, CutOrientation::Horizontal, 50, 0), None);
        assert_eq!(Cut::new(rect(0, 50), CutOrientation::Vertical, 10, 0), None);
    }

    #[test]
    fn edge_trim_clips_kerf_at_the_panel_boundary() {
        let work_rect = rect(100, 50);
        let leading =
            Cut::edge_trim(work_rect, CutOrientation::Vertical, CutEdge::Start, 1, 3).unwrap();
        let trailing =
            Cut::edge_trim(work_rect, CutOrientation::Horizontal, CutEdge::End, 2, 3).unwrap();

        assert_eq!(leading.offset(), 0);
        assert_eq!(leading.kerf_width(), 3);
        assert_eq!(leading.clipped_kerf_width(), 1);
        assert_eq!(
            cut_kerf_geometry(&leading),
            CutKerfGeometry::KerfRect(Rect {
                x: 0,
                y: 0,
                width: 1,
                length: 50,
            })
        );
        assert_eq!(trailing.offset(), 48);
        assert_eq!(trailing.clipped_kerf_width(), 2);
        assert_eq!(
            cut_kerf_geometry(&trailing),
            CutKerfGeometry::KerfRect(Rect {
                x: 0,
                y: 48,
                width: 100,
                length: 2,
            })
        );

        assert_eq!(
            Cut::edge_trim(work_rect, CutOrientation::Vertical, CutEdge::Start, 4, 3),
            None
        );
        assert_eq!(
            Cut::edge_trim(work_rect, CutOrientation::Vertical, CutEdge::End, 0, 3),
            None
        );
    }

    #[test]
    fn preorder_cuts_visits_parent_before_child_subtrees() {
        let root_cut = Cut::new(rect(100, 80), CutOrientation::Horizontal, 50, 3).unwrap();
        let first_child_cut = Cut::new(rect(100, 50), CutOrientation::Vertical, 60, 3).unwrap();
        let second_child_cut = Cut::new(rect(100, 27), CutOrientation::Vertical, 30, 0).unwrap();

        let tree = SliceNode::cut(
            root_cut,
            SliceNode::cut(
                first_child_cut,
                SliceNode::leaf(
                    rect(60, 50),
                    LeafKind::CutPiece {
                        cut_id: PieceId(1),
                        instance: 0,
                    },
                ),
                SliceNode::leaf(rect(37, 50), LeafKind::Waste),
            ),
            SliceNode::cut(
                second_child_cut,
                SliceNode::leaf(rect(30, 27), LeafKind::Waste),
                SliceNode::leaf(rect(70, 27), LeafKind::Waste),
            ),
        );

        let visited = tree
            .preorder_cuts()
            .map(|cut| (cut.orientation(), cut.offset(), cut.kerf_width()))
            .collect::<Vec<_>>();

        assert_eq!(
            visited,
            vec![
                (CutOrientation::Horizontal, 50, 3),
                (CutOrientation::Vertical, 60, 3),
                (CutOrientation::Vertical, 30, 0),
            ]
        );
    }

    #[test]
    fn preorder_cuts_skips_leaf_nodes() {
        let tree = SliceNode::leaf(rect(100, 50), LeafKind::Waste);

        assert_eq!(tree.preorder_cuts().next(), None);
    }

    #[test]
    fn preorder_cuts_visits_edge_trim_and_its_remaining_subtree() {
        let edge_cut = Cut::edge_trim(
            rect(100, 50),
            CutOrientation::Vertical,
            CutEdge::Start,
            1,
            3,
        )
        .unwrap();
        let inner_cut = Cut::new(
            Rect {
                x: 1,
                y: 0,
                width: 99,
                length: 50,
            },
            CutOrientation::Vertical,
            40,
            3,
        )
        .unwrap();
        let tree = SliceNode::edge_cut(
            edge_cut,
            SliceNode::cut(
                inner_cut,
                SliceNode::leaf(
                    Rect {
                        x: 1,
                        y: 0,
                        width: 40,
                        length: 50,
                    },
                    LeafKind::Waste,
                ),
                SliceNode::leaf(
                    Rect {
                        x: 44,
                        y: 0,
                        width: 56,
                        length: 50,
                    },
                    LeafKind::Waste,
                ),
            ),
        );

        assert_eq!(
            tree.preorder_cuts()
                .map(|cut| cut.orientation())
                .collect::<Vec<_>>(),
            vec![CutOrientation::Vertical, CutOrientation::Vertical]
        );
    }

    fn solution_sheet(width: u32, length: u32) -> SolutionSheet {
        SolutionSheet {
            stock_id: PieceId(1),
            width,
            length,
            placed_pieces: Vec::new(),
            waste: Vec::new(),
            cutting_guide: None,
        }
    }

    fn placed_piece(x: u32, y: u32, width: u32, length: u32) -> PlacedPiece {
        PlacedPiece {
            cut_id: PieceId(10),
            instance: 0,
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

    #[test]
    fn solution_sheet_kerf_geometries_use_guillotine_guide_preorder() {
        let root_cut = Cut::new(rect(100, 80), CutOrientation::Horizontal, 50, 3).unwrap();
        let child_cut = Cut::new(rect(100, 50), CutOrientation::Vertical, 60, 3).unwrap();
        let mut sheet = solution_sheet(100, 80);
        sheet.cutting_guide = Some(SliceNode::cut(
            root_cut,
            SliceNode::cut(
                child_cut,
                SliceNode::leaf(
                    rect(60, 50),
                    LeafKind::CutPiece {
                        cut_id: PieceId(1),
                        instance: 0,
                    },
                ),
                SliceNode::leaf(rect(37, 50), LeafKind::Waste),
            ),
            SliceNode::leaf(rect(100, 27), LeafKind::Waste),
        ));

        assert_eq!(
            solution_sheet_kerf_geometries(&sheet, LayoutKind::Guillotine),
            vec![
                CutKerfGeometry::KerfRect(Rect {
                    x: 0,
                    y: 50,
                    width: 100,
                    length: 3,
                }),
                CutKerfGeometry::KerfRect(Rect {
                    x: 60,
                    y: 0,
                    width: 3,
                    length: 50,
                }),
            ]
        );
    }

    #[test]
    fn solution_sheet_kerf_geometries_leave_guillotine_without_guide_empty() {
        let sheet = solution_sheet(100, 80);

        assert_eq!(
            solution_sheet_kerf_geometries(&sheet, LayoutKind::Guillotine),
            Vec::new()
        );
    }

    #[test]
    fn solution_sheet_kerf_geometries_use_nested_uncovered_gaps() {
        let mut sheet = solution_sheet(103, 50);
        sheet.placed_pieces = vec![placed_piece(0, 0, 50, 50), placed_piece(53, 0, 50, 50)];

        assert_eq!(
            solution_sheet_kerf_geometries(&sheet, LayoutKind::Nested),
            vec![CutKerfGeometry::KerfRect(Rect {
                x: 50,
                y: 0,
                width: 3,
                length: 50,
            })]
        );
    }
}
