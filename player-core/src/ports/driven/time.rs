use std::time::Duration;
pub trait Time {
    fn wall_ms(&self) -> u64;
    fn monotonic(&self) -> Duration;
    fn schedule(&mut self, id: u64, deadline: Duration);
    fn cancel(&mut self, id: u64);
}
