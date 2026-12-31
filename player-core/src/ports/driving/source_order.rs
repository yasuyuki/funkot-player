/// Commands carry the source, order and request identity chosen by the
/// driving adapter. A receipt can be replayed without applying the edit twice.
pub trait PlaybackSource {
    type Order;
    type Receipt;
    type Error;
    fn switch_source(&mut self, order: Self::Order) -> Result<Self::Receipt, Self::Error>;
}
