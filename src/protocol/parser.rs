use bytes::{BytesMut, Buf};
use crate::common::{ProtocolError, MAX_FRAME_SIZE};
use crate::protocol::frame::RespFrame;

/// RESP2 协议解析器
pub struct RespParser {
    buffer: BytesMut,
}

impl RespParser {
    pub fn new() -> Self {
        Self {
            buffer: BytesMut::with_capacity(4096),
        }
    }

    /// 喂入新数据
    pub fn feed(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    /// 尝试解析一个完整帧
    pub fn parse_frame(&mut self) -> Result<Option<RespFrame>, ProtocolError> {
        if self.buffer.is_empty() {
            return Ok(None);
        }

        // 检查帧大小
        if self.buffer.len() > MAX_FRAME_SIZE {
            return Err(ProtocolError::FrameTooLarge(MAX_FRAME_SIZE, self.buffer.len()));
        }

        let byte = self.buffer[0];

        match byte {
            b'+' => self.parse_simple_string(),
            b'-' => self.parse_error(),
            b':' => self.parse_integer(),
            b'$' => self.parse_bulk_string(),
            b'*' => self.parse_array(),
            other => Err(ProtocolError::InvalidPrefix(other)),
        }
    }

    fn read_line(&self) -> Option<(&[u8], usize)> {
        for i in 1..self.buffer.len() {
            if self.buffer[i] == b'\n' && i > 0 && self.buffer[i - 1] == b'\r' {
                let line = &self.buffer[1..i - 1];
                return Some((line, i + 1));
            }
        }
        None
    }

    fn parse_simple_string(&mut self) -> Result<Option<RespFrame>, ProtocolError> {
        if let Some((line, consumed)) = self.read_line() {
            let s = match std::str::from_utf8(line) {
                Ok(s) => s.to_string(),
                Err(_) => return Err(ProtocolError::InvalidInteger("<utf8 error>".to_string())),
            };
            self.buffer.advance(consumed);
            Ok(Some(RespFrame::SimpleString(s)))
        } else {
            Ok(None)
        }
    }

    fn parse_error(&mut self) -> Result<Option<RespFrame>, ProtocolError> {
        if let Some((line, consumed)) = self.read_line() {
            let s = match std::str::from_utf8(line) {
                Ok(s) => s.to_string(),
                Err(_) => return Err(ProtocolError::InvalidInteger("<utf8 error>".to_string())),
            };
            self.buffer.advance(consumed);
            Ok(Some(RespFrame::Error(s)))
        } else {
            Ok(None)
        }
    }

    fn parse_integer(&mut self) -> Result<Option<RespFrame>, ProtocolError> {
        if let Some((line, consumed)) = self.read_line() {
            let s = match std::str::from_utf8(line) {
                Ok(s) => s,
                Err(_) => return Err(ProtocolError::InvalidInteger("<utf8 error>".to_string())),
            };
            let n: i64 = s
                .parse()
                .map_err(|_| ProtocolError::InvalidInteger(s.to_string()))?;
            self.buffer.advance(consumed);
            Ok(Some(RespFrame::Integer(n)))
        } else {
            Ok(None)
        }
    }

    fn parse_bulk_string(&mut self) -> Result<Option<RespFrame>, ProtocolError> {
        if let Some((line, consumed)) = self.read_line() {
            let s = match std::str::from_utf8(line) {
                Ok(s) => s,
                Err(_) => return Err(ProtocolError::InvalidInteger("<utf8 error>".to_string())),
            };
            let len: i64 = s
                .parse()
                .map_err(|_| ProtocolError::InvalidInteger(s.to_string()))?;

            if len == -1 {
                self.buffer.advance(consumed);
                return Ok(Some(RespFrame::BulkString(None)));
            }

            if len < 0 {
                return Err(ProtocolError::InvalidInteger(format!(
                    "负数长度: {}",
                    len
                )));
            }

            let len = len as usize;
            let total_needed = consumed + len + 2; // +2 for trailing \r\n

            if self.buffer.len() < total_needed {
                return Ok(None);
            }

            // 验证尾部 \r\n
            if self.buffer[consumed + len] != b'\r' || self.buffer[consumed + len + 1] != b'\n' {
                return Err(ProtocolError::InvalidLineEnding);
            }

            let data = self.buffer[consumed..consumed + len].to_vec();
            self.buffer.advance(total_needed);

            Ok(Some(RespFrame::BulkString(Some(data))))
        } else {
            Ok(None)
        }
    }

    fn parse_array(&mut self) -> Result<Option<RespFrame>, ProtocolError> {
        if let Some((line, consumed)) = self.read_line() {
            let s = match std::str::from_utf8(line) {
                Ok(s) => s,
                Err(_) => return Err(ProtocolError::InvalidInteger("<utf8 error>".to_string())),
            };
            let count: i64 = s
                .parse()
                .map_err(|_| ProtocolError::InvalidInteger(s.to_string()))?;

            if count == -1 {
                self.buffer.advance(consumed);
                return Ok(Some(RespFrame::Array(None)));
            }

            if count < 0 {
                return Err(ProtocolError::InvalidInteger(format!(
                    "负数数组长度: {}",
                    count
                )));
            }

            let count = count as usize;
            self.buffer.advance(consumed);

            let mut frames = Vec::with_capacity(count);
            for _ in 0..count {
                match self.parse_frame()? {
                    Some(frame) => frames.push(frame),
                    None => {
                        return Err(ProtocolError::Incomplete);
                    }
                }
            }

            Ok(Some(RespFrame::Array(Some(frames))))
        } else {
            Ok(None)
        }
    }
}

impl Default for RespParser {
    fn default() -> Self {
        Self::new()
    }
}