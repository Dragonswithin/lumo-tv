// SPDX-License-Identifier: GPL-2.0-or-later
// Included only in the clocked host copy's tv::hub::web::tests.
impl Tv {
    pub(crate) fn notice_fixture(ticket: u64, app: &str) -> Self {
        let now = Instant::now();
        let mut t = tv(now, None);
        t.input = crate::input::Input::HDMI_1;
        t.signal = Some(crate::signal::Signal {
            width: 1920,
            height: 1080,
            interlaced: false,
            rate: 60,
            hdr: None,
        });
        t.hub.as_mut().unwrap().web = Some(Visit::open(ticket, &format!("web.{app}"), now));
        t
    }
}
