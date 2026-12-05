//! Own the hardware and controller together so unwinding or a disconnected
//! worker queue releases the profile and volume just like explicit shutdown.

use super::state::StereoController;
use super::traits::BluetoothHal;

pub(super) struct Session<H: BluetoothHal> {
    pub hal: H,
    pub controller: StereoController<H>,
}

impl<H: BluetoothHal> Drop for Session<H> {
    fn drop(&mut self) {
        self.controller.shutdown(&mut self.hal);
    }
}
