use super::is::is_cjk;
use super::split::split_trailing_forward_sticky_cluster;
use super::types::RangeSeg;
use super::types::SegmentBreakKind;

#[derive(Debug, Clone)]
pub struct MergedSegmentation {
    pub texts: Vec<String>,
    pub is_word_like: Vec<bool>,
    pub kinds: Vec<SegmentBreakKind>,
    pub starts: Vec<usize>,
}

impl MergedSegmentation {
    pub fn len(&self) -> usize {
        self.texts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }
}

pub(super) fn carry_trailing_forward_sticky_across_cjk_boundary_in_place(
    normalized: &str,
    segs: &mut [RangeSeg],
) {
    for i in 0..segs.len().saturating_sub(1) {
        if segs[i].kind != SegmentBreakKind::Text || segs[i + 1].kind != SegmentBreakKind::Text {
            continue;
        }
        let text_i = segs[i].slice(normalized);
        let text_next = segs[i + 1].slice(normalized);
        if !is_cjk(text_i) || !is_cjk(text_next) {
            continue;
        }
        let Some((head, _tail)) = split_trailing_forward_sticky_cluster(text_i) else {
            continue;
        };
        let split_pos = segs[i].start + head.len();
        segs[i].end = split_pos;
        segs[i + 1].start = split_pos;
    }
}
