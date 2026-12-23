use std::fs::{File, OpenOptions};
use std::io;

pub struct NamedPipeTransport {
    pipe_name: String,
    writer: Option<File>,
}

impl NamedPipeTransport {
    pub fn new(pipe_name: impl Into<String>) -> Self {
        Self {
            pipe_name: pipe_name.into(),
            writer: None,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.writer.is_some()
    }

    pub fn connect(&mut self) -> io::Result<()> {
        // 断开旧连接后才创建新连接
        self.disconnect();
        let pipe_path = format!("\\\\.\\pipe\\{}", self.pipe_name);
        // 同步打开命名管道；内部调用 CreateFileW，无 FILE_FLAG_OVERLAPPED
        let f = OpenOptions::new().write(true).open(&pipe_path)?;
        self.writer = Some(f);
        Ok(())
    }

    /// 写入全部字节；失败时返回错误和已成功写入的字节数，供上层只重发未完整送达的消息。
    pub fn send_all_tracked(&mut self, data: &[u8]) -> Result<(), (io::Error, usize)> {
        use std::io::Write;
        let writer = match self.writer.as_mut() {
            Some(w) => w,
            None => {
                return Err((
                    io::Error::new(io::ErrorKind::NotConnected, "Not connected"),
                    0,
                ))
            }
        };
        let mut offset = 0usize;
        while offset < data.len() {
            match writer.write(&data[offset..]) {
                Ok(0) => {
                    return Err((
                        io::Error::new(io::ErrorKind::WriteZero, "failed to write whole buffer"),
                        offset,
                    ))
                }
                Ok(n) => offset += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err((e, offset)),
            }
        }
        match writer.flush() {
            Ok(()) => Ok(()),
            Err(e) => Err((e, offset)),
        }
    }

    pub fn disconnect(&mut self) {
        self.writer = None;
    }
}

impl Drop for NamedPipeTransport {
    fn drop(&mut self) {
        self.disconnect();
    }
}
