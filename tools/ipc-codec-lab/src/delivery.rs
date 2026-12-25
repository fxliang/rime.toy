//! Minimal acceptance model for the experiment, not a complete input protocol.
#[derive(Debug)]
pub struct DeliveryGate {
    pub epoch: u64,
    pub context: u64,
    pub revision: u64,
    pub cancel_seq: u64,
    pub retired_seq: u64,
    pub applied_seq: u64,
}
impl DeliveryGate {
    /// Simulates a successful host edit. Merely receiving a frame must not
    /// advance applied_seq; canceled inputs only advance retired_seq.
    pub fn apply_result(&mut self, epoch: u64, context: u64, revision: u64, seq: u64) -> bool {
        if epoch != self.epoch
            || context != self.context
            || revision != self.revision
            || seq <= self.cancel_seq
            || self.retired_seq.checked_add(1) != Some(seq)
        {
            return false;
        }
        self.applied_seq = seq;
        self.retired_seq = seq;
        true
    }
    pub fn suggestion(&self, epoch: u64, context: u64, revision: u64) -> bool {
        epoch == self.epoch && context == self.context && revision == self.revision
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_reconnect_cancel_and_duplicates() {
        let mut g = DeliveryGate {
            epoch: 1,
            context: 10,
            revision: 1,
            cancel_seq: 0,
            retired_seq: 0,
            applied_seq: 0,
        };
        assert!(!g.apply_result(1, 10, 1, 2)); // Out of order cannot skip an edit.
        assert!(g.apply_result(1, 10, 1, 1));
        assert!(!g.apply_result(1, 10, 1, 1)); // Duplicate.
        g.context = 11;
        assert!(!g.apply_result(1, 10, 1, 2));
        g.revision = 2;
        g.cancel_seq = 2;
        g.retired_seq = 2; // Cancellation retires seq 2 without applying it.
        assert_eq!(g.applied_seq, 1);
        assert!(!g.apply_result(1, 11, 1, 2));
        assert!(!g.suggestion(1, 11, 1));
        assert!(g.apply_result(1, 11, 2, 3));
        g.epoch = 2;
        assert!(!g.apply_result(1, 11, 2, 4));
        assert!(!g.suggestion(1, 11, 2));
        assert!(g.apply_result(2, 11, 2, 4));
    }
}
