use super::detection::DetectedTextId;
use std::sync::atomic::{AtomicU64, Ordering};

/// Settings controlling how detected text is transformed for post-production preview and export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConversionConfig {
    pub opencc_mode: Option<&'static str>,
    pub preserve_line_breaks: bool,
}

impl Default for ConversionConfig {
    fn default() -> Self {
        Self {
            opencc_mode: None,
            preserve_line_breaks: true,
        }
    }
}

impl ConversionConfig {
    pub const fn new(opencc_mode: Option<&'static str>, preserve_line_breaks: bool) -> Self {
        Self {
            opencc_mode,
            preserve_line_breaks,
        }
    }

    pub const fn is_active(self) -> bool {
        self.opencc_mode.is_some() || !self.preserve_line_breaks
    }
}

#[derive(Debug, Clone)]
pub struct ConversionInput {
    pub id: DetectedTextId,
    pub text_generation: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionOutput {
    pub id: DetectedTextId,
    pub text_generation: u64,
    pub text: Option<String>,
}

struct ConvertRequest {
    config: ConversionConfig,
    items: Vec<ConversionInput>,
    reply: async_channel::Sender<ConversionOutput>,
}

static NEXT_CONVERTER_ID: AtomicU64 = AtomicU64::new(1);

/// Owns a cached `opencc::OpenCC` converter on a dedicated blocking thread and serves
/// single-cue and batch text transformation requests over a channel.
#[derive(Clone)]
pub struct ConversionHandle {
    requests: async_channel::Sender<ConvertRequest>,
}

// impl Default for ConversionHandle {
//     fn default() -> Self {
//         Self::spawn()
//     }
// }

impl ConversionHandle {
    pub fn spawn() -> Self {
        let (requests_tx, requests_rx) = async_channel::unbounded::<ConvertRequest>();
        let id = NEXT_CONVERTER_ID.fetch_add(1, Ordering::Relaxed);

        std::thread::Builder::new()
            .name(format!("text-converter-{id}"))
            .spawn(move || worker_loop(requests_rx))
            .expect("spawning text converter thread");

        Self {
            requests: requests_tx,
        }
    }

    pub async fn convert_one(
        &self,
        config: ConversionConfig,
        item: ConversionInput,
    ) -> Option<ConversionOutput> {
        let (reply_tx, reply_rx) = async_channel::bounded(1);
        self.requests
            .send(ConvertRequest {
                config,
                items: vec![item],
                reply: reply_tx,
            })
            .await
            .ok()?;
        reply_rx.recv().await.ok()
    }

    pub fn convert_stream(
        &self,
        config: ConversionConfig,
        items: Vec<ConversionInput>,
    ) -> impl futures::Stream<Item = ConversionOutput> + Send + use<> {
        let (reply_tx, reply_rx) = async_channel::bounded(items.len().clamp(1, 32));
        let _ = self.requests.try_send(ConvertRequest {
            config,
            items,
            reply: reply_tx,
        });
        reply_rx
    }
}

fn worker_loop(requests_rx: async_channel::Receiver<ConvertRequest>) {
    let mut opencc: Option<(&'static str, opencc::OpenCC)> = None;

    while let Ok(request) = requests_rx.recv_blocking() {
        if request.reply.is_closed() {
            continue;
        }

        let converter = request.config.opencc_mode.and_then(|mode| {
            if opencc.as_ref().map(|(cached, _)| *cached) != Some(mode) {
                opencc = Some((mode, opencc::OpenCC::new(mode)));
            }
            opencc.as_ref().map(|(_, cc)| cc)
        });

        for item in request.items {
            if request.reply.is_closed() {
                break;
            }
            let text = transform_text(converter, &item.text, request.config.preserve_line_breaks);
            if request
                .reply
                .send_blocking(ConversionOutput {
                    id: item.id,
                    text_generation: item.text_generation,
                    text,
                })
                .is_err()
            {
                break;
            }
        }
    }
}

fn transform_text(
    converter: Option<&opencc::OpenCC>,
    original: &str,
    preserve_line_breaks: bool,
) -> Option<String> {
    // both being set means that truly nothing have to be changed, therefore early return
    if converter.is_none() && preserve_line_breaks {
        return None;
    }
    let text = converter.map_or_else(|| original.to_owned(), |cc| cc.convert(original));
    Some(if preserve_line_breaks {
        text
    } else {
        text.lines().collect::<Vec<_>>().join(" ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use smol::block_on;

    #[test]
    fn converts_opencc_and_strips_line_breaks() {
        let handle = ConversionHandle::spawn();
        let config = ConversionConfig::new(Some("s2t.json"), false);
        let id = DetectedTextId(7);

        let output = block_on(handle.convert_one(
            config,
            ConversionInput {
                id,
                text_generation: 3,
                text: "汉字\n测试".to_owned(),
            },
        ))
        .expect("worker should reply");

        assert_eq!(
            output,
            ConversionOutput {
                id,
                text_generation: 3,
                text: Some("漢字 測試".to_owned()),
            }
        );
    }

    #[test]
    fn inactive_config_produces_none() {
        let handle = ConversionHandle::spawn();
        let output = block_on(handle.convert_one(
            ConversionConfig::default(),
            ConversionInput {
                id: DetectedTextId(1),
                text_generation: 0,
                text: "汉字\n测试".to_owned(),
            },
        ))
        .expect("worker should reply");

        assert_eq!(output.text, None);
    }

    #[test]
    fn convert_stream_emits_each_item_in_order() {
        let handle = ConversionHandle::spawn();
        let config = ConversionConfig::new(Some("s2t.json"), true);
        let outputs: Vec<_> = block_on(
            handle
                .convert_stream(
                    config,
                    vec![
                        ConversionInput {
                            id: DetectedTextId(1),
                            text_generation: 0,
                            text: "汉字".to_owned(),
                        },
                        ConversionInput {
                            id: DetectedTextId(2),
                            text_generation: 1,
                            text: "简体".to_owned(),
                        },
                    ],
                )
                .collect(),
        );

        assert_eq!(
            outputs,
            vec![
                ConversionOutput {
                    id: DetectedTextId(1),
                    text_generation: 0,
                    text: Some("漢字".to_owned()),
                },
                ConversionOutput {
                    id: DetectedTextId(2),
                    text_generation: 1,
                    text: Some("簡體".to_owned()),
                },
            ]
        );
    }
}
