//! The scan and edit implementation moves here in W1-09.
pub trait Library {
    type Error;
    fn scan(&mut self) -> Result<u64, Self::Error>;
    fn reset_analysis(&mut self) -> Result<(), Self::Error>;
}
