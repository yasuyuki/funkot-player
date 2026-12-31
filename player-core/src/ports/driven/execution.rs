pub trait Execution {
    type Job;
    fn next_id(&mut self) -> u64;
    fn submit(&mut self, id: u64, job: Self::Job);
    fn cancel(&mut self, id: u64);
    fn completed(&mut self) -> Option<u64>;
}
