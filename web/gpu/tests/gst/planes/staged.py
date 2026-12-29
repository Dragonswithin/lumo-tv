# SPDX-License-Identifier: GPL-2.0-or-later
"""Keep the movie ordinal through priming in the clocked Litefin guest."""


def stage(here, replace, line, dual, timeline):
    """Apply after the normal publisher and lower_plane patches."""
    frame, publisher = (here / "staged.rs").read_text().split("// base/src/dual.rs\n")
    checks, priming = (here / "staged_test.rs").read_text().split("// base/src/media_visit/timeline.rs\n")

    # Only the timeline's private clone can carry a nonzero sample marker.
    # Decoding a wire message always starts with a fresh unnumbered frame.
    line = replace(line, "pub struct Frame(Arc<Picture>, u32);",
                   "pub struct Frame(Arc<Picture>, u32, u32);")
    line = replace(line, "Self(Arc::new(picture), 0)", "Self(Arc::new(picture), 0, 0)")
    line = replace(line, "Self(self.0, serial)", "Self(self.0, serial, self.2)")
    line = replace(line, "impl Frame {\n    fn unnumbered", frame + "impl Frame {\n    fn unnumbered")
    timeline = replace(timeline, "self.staged = Some(frame.clone());",
                       "self.staged = Some(frame.stage_movie(self.staged.as_ref()));")

    receive = "    pub(crate) fn receive(&mut self, frame: Frame) -> Result<Frame> {"
    dual = replace(dual, receive, receive + """
        if let Some(sample) = frame.staged_sample() {
            return self.receive_staged(frame, sample);
        }""")
    return line, dual + "\n" + publisher + "\n" + checks, timeline + "\n" + priming
