/// A handle is owned by one render state. Rendering and polling must use
/// the same handle, including when an audition temporarily replaces the mix.
pub trait CoreEngine {
    type Events;
    fn render(&mut self, out: &mut [f32]) -> usize;
    fn poll_events(&mut self) -> Self::Events;
    fn current_index(&self) -> Option<usize>;
    fn next_ready(&self) -> bool;
    fn finished(&self) -> bool;
    fn jump_paused(&mut self);
    fn stop(&mut self);
}
pub trait FutureUpdate {
    type Token;
    type Replacement;
    type Retired;
    type Error;
    fn begin(&mut self) -> Result<Self::Token, Self::Error>;
    fn commit(&mut self, token: Self::Token, replacement: Self::Replacement) -> Self::Retired;
    fn abort(&mut self, token: Self::Token);
}
pub fn active<'a, E>(main: &'a mut E, audition: &'a mut Option<E>) -> &'a mut E {
    audition.as_mut().unwrap_or(main)
}
