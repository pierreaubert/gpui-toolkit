use parking_lot::Mutex;
use smallvec::SmallVec;

pub(crate) struct WindowListWrapper(pub(crate) Mutex<SmallVec<[usize; 4]>>);

impl WindowListWrapper {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(SmallVec::new()))
    }
}
