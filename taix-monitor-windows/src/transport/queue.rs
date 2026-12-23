use super::pipe::NamedPipeTransport;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{debug, warn};

const MAX_QUEUED: usize = 2048;
const PENDING_TTL: Duration = Duration::from_secs(300);
const RECONNECT_MIN: Duration = Duration::from_millis(500);
const RECONNECT_MAX: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct TimedMessage {
    data: Arc<[u8]>,
    enqueued_at: Instant,
}

impl TimedMessage {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data: Arc::from(data),
            enqueued_at: Instant::now(),
        }
    }

    fn is_current(&self) -> bool {
        is_current_message(&self.data)
    }
}

pub struct MessageQueue {
    inner: Arc<Inner>,
    _consumer: Option<thread::JoinHandle<()>>,
}

struct Inner {
    buf: Mutex<VecDeque<TimedMessage>>,
    ready: Condvar,
    running: AtomicBool,
    pipe_name: String,
}

impl MessageQueue {
    pub fn new(pipe_name: &str) -> Self {
        let inner = Arc::new(Inner {
            buf: Mutex::new(VecDeque::with_capacity(256)),
            ready: Condvar::new(),
            running: AtomicBool::new(true),
            pipe_name: pipe_name.to_owned(),
        });

        let inner_clone = Arc::clone(&inner);
        let _consumer = thread::spawn(move || {
            let mut transport = NamedPipeTransport::new(&inner_clone.pipe_name);
            let mut pending: Vec<TimedMessage> = Vec::new();
            let mut backoff = RECONNECT_MIN;

            while inner_clone.running.load(Ordering::Relaxed) {
                let batch = {
                    let mut buf = inner_clone.buf.lock().unwrap_or_else(|e| e.into_inner());
                    if buf.is_empty() && pending.is_empty() {
                        let guard = inner_clone
                            .ready
                            .wait(buf)
                            .unwrap_or_else(|e| e.into_inner());
                        drop(guard);
                        continue;
                    }
                    trim_pending(&mut pending);
                    let mut all: Vec<TimedMessage> = pending.drain(..).collect();
                    all.extend(buf.drain(..));
                    dedup_current(all)
                };

                match send_batch(&mut transport, batch) {
                    Ok(()) => {
                        backoff = RECONNECT_MIN;
                    }
                    Err(unsent) => {
                        pending = unsent;
                        trim_pending(&mut pending);
                        thread::sleep(backoff);
                        backoff = (backoff * 2).min(RECONNECT_MAX);
                    }
                }
            }

            if !pending.is_empty() {
                let batch = {
                    let mut buf = inner_clone.buf.lock().unwrap_or_else(|e| e.into_inner());
                    let mut all: Vec<TimedMessage> = pending.drain(..).collect();
                    all.extend(buf.drain(..));
                    dedup_current(all)
                };
                let _ = send_batch(&mut transport, batch);
            }
        });

        Self {
            inner,
            _consumer: Some(_consumer),
        }
    }

    pub fn enqueue(&self, data: Vec<u8>) {
        let mut buf = self.inner.buf.lock().unwrap_or_else(|e| e.into_inner());
        push_queued(&mut buf, TimedMessage::new(data));
        drop(buf);
        self.inner.ready.notify_one();
    }
}

fn trim_pending(pending: &mut Vec<TimedMessage>) {
    let now = Instant::now();
    pending.retain(|m| !m.is_current() || now.duration_since(m.enqueued_at) < PENDING_TTL);
    if pending.len() > MAX_QUEUED {
        let overflow = pending.len() - MAX_QUEUED;
        pending.drain(0..overflow);
        warn!(
            target: "message_queue",
            "Pending messages overflow, dropped {} oldest", overflow
        );
    }
}

fn push_queued(buf: &mut VecDeque<TimedMessage>, msg: TimedMessage) {
    if msg.is_current() {
        buf.retain(|m| !m.is_current());
    }
    if buf.len() >= MAX_QUEUED {
        if msg.is_current() {
            warn!(target: "message_queue", "Queue full, dropped incoming current message");
            return;
        }
        if let Some(pos) = buf.iter().position(|m| m.is_current()) {
            buf.remove(pos);
            warn!(target: "message_queue", "Queue full, dropped one current message");
        } else {
            buf.pop_front();
            warn!(target: "message_queue", "Queue full, dropped oldest message");
        }
    }
    buf.push_back(msg);
}

fn dedup_current(messages: Vec<TimedMessage>) -> Vec<TimedMessage> {
    let last_current = messages.iter().rposition(TimedMessage::is_current);
    let Some(last_current) = last_current else {
        return messages;
    };
    messages
        .into_iter()
        .enumerate()
        .filter(|(idx, m)| !m.is_current() || *idx == last_current)
        .map(|(_, m)| m)
        .collect()
}

fn build_payload(batch: &[TimedMessage]) -> Vec<u8> {
    let total: usize = batch.iter().map(|m| m.data.len()).sum();
    let mut payload = Vec::with_capacity(total);
    for m in batch {
        payload.extend_from_slice(&m.data);
    }
    payload
}

fn is_current_message(data: &[u8]) -> bool {
    data.starts_with(br#"{"t":"current""#)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(data: &str) -> TimedMessage {
        TimedMessage::new(data.as_bytes().to_vec())
    }

    #[test]
    fn distinguishes_current_from_state_changes() {
        assert!(is_current_message(br#"{"t":"current","p":"chrome.exe"}"#));
        assert!(!is_current_message(br#"{"t":"app","p":"chrome.exe"}"#));
        assert!(!is_current_message(br#"{"t":"sleep"}"#));
        assert!(!is_current_message(br#"{"t":"wake"}"#));
    }

    #[test]
    fn latest_current_keeps_position_after_newer_app() {
        let batch = vec![
            msg("{\"t\":\"current\",\"p\":\"old\"}\n"),
            msg("{\"t\":\"app\",\"p\":\"old\"}\n"),
            msg("{\"t\":\"current\",\"p\":\"new\"}\n"),
        ];
        let out = dedup_current(batch);
        assert_eq!(out.len(), 2);
        assert_eq!(&*out[0].data, b"{\"t\":\"app\",\"p\":\"old\"}\n");
        assert_eq!(&*out[1].data, b"{\"t\":\"current\",\"p\":\"new\"}\n");
    }

    #[test]
    fn push_replaces_older_current_and_appends_new_one() {
        let mut buf = VecDeque::new();
        push_queued(&mut buf, msg("{\"t\":\"current\",\"p\":\"first\"}\n"));
        push_queued(&mut buf, msg("{\"t\":\"app\",\"p\":\"work\"}\n"));
        push_queued(&mut buf, msg("{\"t\":\"current\",\"p\":\"second\"}\n"));
        assert_eq!(buf.len(), 2);
        assert_eq!(&*buf[0].data, b"{\"t\":\"app\",\"p\":\"work\"}\n");
        assert_eq!(&*buf[1].data, b"{\"t\":\"current\",\"p\":\"second\"}\n");
    }

    #[test]
    fn full_queue_drops_incoming_current_before_durable_messages() {
        let mut buf = VecDeque::new();
        for i in 0..MAX_QUEUED {
            push_queued(&mut buf, msg(&format!("{{\"t\":\"app\",\"p\":\"{i}\"}}\n")));
        }
        push_queued(&mut buf, msg("{\"t\":\"current\",\"p\":\"heartbeat\"}\n"));
        assert_eq!(buf.len(), MAX_QUEUED);
        assert!(buf.iter().all(|m| !m.is_current()));
        assert_eq!(&*buf[0].data, b"{\"t\":\"app\",\"p\":\"0\"}\n");
    }

    #[test]
    fn payload_concatenates_lines_in_order() {
        let batch = vec![
            msg("{\"t\":\"app\",\"p\":\"a\"}\n"),
            msg("{\"t\":\"current\",\"p\":\"b\"}\n"),
        ];
        let payload = build_payload(&batch);
        assert_eq!(
            payload,
            b"{\"t\":\"app\",\"p\":\"a\"}\n{\"t\":\"current\",\"p\":\"b\"}\n"
        );
    }

    #[test]
    fn partial_send_only_retries_unsent_suffix() {
        let batch = vec![
            msg("{\"t\":\"app\",\"p\":\"a\"}\n"),
            msg("{\"t\":\"app\",\"p\":\"b\"}\n"),
            msg("{\"t\":\"current\",\"p\":\"c\"}\n"),
        ];
        assert_eq!(first_unsent_message(&batch, 0), 0);
        // 第一条仅写了一半：整条重发
        assert_eq!(first_unsent_message(&batch, 5), 0);
        // 第一条完整：从第二条开始
        assert_eq!(first_unsent_message(&batch, batch[0].data.len()), 1);
        // 第二条写了一半：第一条不重发
        assert_eq!(
            first_unsent_message(&batch, batch[0].data.len() + 3),
            1
        );
        // 全部写完
        let total: usize = batch.iter().map(|m| m.data.len()).sum();
        assert_eq!(first_unsent_message(&batch, total), batch.len());
    }
}

fn send_batch(
    transport: &mut NamedPipeTransport,
    batch: Vec<TimedMessage>,
) -> Result<(), Vec<TimedMessage>> {
    if batch.is_empty() {
        return Ok(());
    }

    if !transport.is_connected() {
        if let Err(e) = transport.connect() {
            debug!(target: "message_queue", "Pipe connect failed: {}", e);
            return Err(batch);
        }
        debug!(target: "message_queue", "Pipe connected");
    }

    let payload = build_payload(&batch);
    match transport.send_all_tracked(&payload) {
        Ok(()) => Ok(()),
        Err((e, written)) => {
            warn!(
                target: "message_queue",
                "Pipe send failed after {} bytes: {}", written, e
            );
            transport.disconnect();
            let start = first_unsent_message(&batch, written);
            if start >= batch.len() {
                Ok(())
            } else {
                Err(batch[start..].to_vec())
            }
        }
    }
}

/// 已写入前 `written` 字节时，第一条未完整写入的消息下标。
/// 完整送达的消息不再重发，避免重连后重复执行；只写了半条的消息会被整条重发。
fn first_unsent_message(batch: &[TimedMessage], written: usize) -> usize {
    let mut end = 0usize;
    for (idx, msg) in batch.iter().enumerate() {
        end += msg.data.len();
        if written < end {
            return idx;
        }
    }
    batch.len()
}
