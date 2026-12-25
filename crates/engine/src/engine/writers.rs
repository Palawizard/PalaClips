use std::thread::JoinHandle;

// The threads that end a file by themselves. An MP4 without its end cannot be read: the engine waits for them.
#[derive(Debug, Default)]
pub(super) struct Writers(Vec<JoinHandle<()>>);

impl Writers {
    pub(super) fn keep(&mut self, writer: JoinHandle<()>) {
        self.0.retain(|writer| !writer.is_finished());
        self.0.push(writer);
    }

    pub(super) fn take_from(&mut self, other: &mut Self) {
        self.0.append(&mut other.0);
    }

    pub(super) fn finish(&mut self) {
        for writer in self.0.drain(..) {
            if writer.join().is_err() {
                tracing::error!("a file being written was left without its end");
            }
        }
    }

    #[cfg(test)]
    pub(super) fn count(&self) -> usize {
        self.0.len()
    }
}
