use crate::error::NetError;

pub(crate) struct BodyBuffer {
    bytes: Vec<u8>,
    filled: usize,
    limit: usize,
}

impl BodyBuffer {
    pub(crate) const fn with_limit(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            filled: 0,
            limit,
        }
    }

    pub(crate) fn next_chunk(&mut self, available: usize) -> Result<&mut [u8], NetError> {
        let end = self
            .filled
            .checked_add(available)
            .filter(|end| *end <= self.limit)
            .ok_or(NetError::ResponseTooLarge { limit: self.limit })?;
        self.bytes.resize(end, 0);
        Ok(&mut self.bytes[self.filled..])
    }

    pub(crate) fn commit(&mut self, read: usize) {
        self.filled = self.filled.saturating_add(read).min(self.bytes.len());
        self.bytes.truncate(self.filled);
    }

    pub(crate) fn into_bytes(mut self) -> Vec<u8> {
        self.bytes.truncate(self.filled);
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_are_appended_in_order() {
        let mut body = BodyBuffer::with_limit(16);
        body.next_chunk(3).unwrap().copy_from_slice(b"abc");
        body.commit(3);
        body.next_chunk(2).unwrap().copy_from_slice(b"de");
        body.commit(2);
        assert_eq!(body.into_bytes(), b"abcde");
    }

    #[test]
    fn a_short_read_keeps_only_the_bytes_read() {
        let mut body = BodyBuffer::with_limit(16);
        body.next_chunk(4).unwrap()[..2].copy_from_slice(b"ab");
        body.commit(2);
        assert_eq!(body.into_bytes(), b"ab");
    }

    #[test]
    fn a_body_may_fill_the_limit_exactly() {
        let mut body = BodyBuffer::with_limit(4);
        body.next_chunk(4).unwrap().copy_from_slice(b"abcd");
        body.commit(4);
        assert_eq!(body.into_bytes(), b"abcd");
    }

    #[test]
    fn a_body_over_the_limit_is_refused() {
        let mut body = BodyBuffer::with_limit(4);
        body.next_chunk(3).unwrap();
        body.commit(3);
        assert!(matches!(
            body.next_chunk(2),
            Err(NetError::ResponseTooLarge { limit: 4 })
        ));
    }

    #[test]
    fn a_read_longer_than_the_chunk_is_clamped() {
        let mut body = BodyBuffer::with_limit(8);
        body.next_chunk(2).unwrap().copy_from_slice(b"ab");
        body.commit(10);
        assert_eq!(body.into_bytes(), b"ab");
    }
}
