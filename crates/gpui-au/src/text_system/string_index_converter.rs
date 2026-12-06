#[derive(Debug, Clone)]
pub(super) struct StringIndexConverter<'a> {
    pub(super) text: &'a str,
    pub(super) is_ascii: bool,
    pub(super) utf8_ix: usize,
    pub(super) utf16_ix: usize,
}

impl<'a> StringIndexConverter<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        Self {
            text,
            is_ascii: text.is_ascii(),
            utf8_ix: 0,
            utf16_ix: 0,
        }
    }

    pub(super) fn advance_to_utf16_ix(&mut self, utf16_target: usize) {
        if self.is_ascii {
            let clamped = utf16_target.min(self.text.len());
            self.utf8_ix = clamped;
            self.utf16_ix = clamped;
            return;
        }
        if utf16_target == self.utf16_ix {
            return;
        }
        if utf16_target > self.utf16_ix {
            for (ix, c) in self.text[self.utf8_ix..].char_indices() {
                if self.utf16_ix >= utf16_target {
                    self.utf8_ix += ix;
                    return;
                }
                self.utf16_ix += c.len_utf16();
            }
            self.utf8_ix = self.text.len();
        } else {
            for c in self.text[..self.utf8_ix].chars().rev() {
                self.utf8_ix -= c.len_utf8();
                self.utf16_ix -= c.len_utf16();
                if self.utf16_ix <= utf16_target {
                    return;
                }
            }
            self.utf8_ix = 0;
            self.utf16_ix = 0;
        }
    }

    pub(super) fn rewind_to_utf16_ix(&mut self, utf16_target: usize) {
        self.advance_to_utf16_ix(utf16_target);
    }
}
