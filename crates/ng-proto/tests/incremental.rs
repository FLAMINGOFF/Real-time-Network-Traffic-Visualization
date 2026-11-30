use ng_proto::{HelperMsg, HelperReader, encode_helper};
use std::io::{self, Read};

#[test]
fn short_timeouts_preserve_two_fragmented_frames() {
    struct Intermittent<'a> {
        bytes: &'a [u8],
        blocked: bool,
    }
    impl Read for Intermittent<'_> {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            self.blocked = !self.blocked;
            if self.blocked {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.bytes.read(&mut output[..1])
        }
    }
    let mut bytes = Vec::new();
    for nonce in [97, 3000] {
        encode_helper(&HelperMsg::Pong { nonce }, &mut bytes).unwrap();
    }
    let mut input = Intermittent {
        bytes: &bytes,
        blocked: false,
    };
    let mut reader = HelperReader::default();
    let mut result = Vec::new();
    while !input.bytes.is_empty() {
        if let Some(message) = reader.read_next(&mut input).unwrap() {
            result.push(message);
        }
    }
    assert_eq!(
        result,
        vec![
            HelperMsg::Pong { nonce: 97 },
            HelperMsg::Pong { nonce: 3000 }
        ]
    );
    assert!(reader.read_next(&mut input).unwrap().is_none());
    assert_eq!(
        reader.read_next(&mut input).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
}
