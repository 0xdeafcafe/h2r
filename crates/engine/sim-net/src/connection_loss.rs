//! Whether an open endpoint lost its connection, and why.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum LossReason {
    Connection = 11,
    MessageQueue = 12,
}

pub trait LossState {
    type Error;
    fn endpoint_open(&mut self) -> Result<u8, Self::Error>;
    fn endpoint_lost(&mut self) -> Result<u8, Self::Error>;
    /// Whether the caller asked for the reason.
    fn loss_reason_wanted(&mut self) -> Result<bool, Self::Error>;
    fn report_loss(&mut self, reason: LossReason) -> Result<(), Self::Error>;
}

pub fn connection_lost<S: LossState>(
    endpoint: &mut S,
    reason: LossReason,
) -> Result<bool, S::Error> {
    let lost = endpoint.endpoint_open()? != 0 && endpoint.endpoint_lost()? != 0;
    if lost && endpoint.loss_reason_wanted()? {
        endpoint.report_loss(reason)?;
    }
    Ok(lost)
}
