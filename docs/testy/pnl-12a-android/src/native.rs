// Minimum wire fields from the SDK emulator's emulator_controller.proto.
use super::{BYTES, HEIGHT, WIDTH};
use anyhow::{Context, Result, ensure};
use prost::Message;
use std::io::{Read, Seek};
use tempfile::NamedTempFile;
use tonic::{
    Request, Streaming, client::Grpc, codegen::http::uri::PathAndQuery, transport::Channel,
};
use tonic_prost::ProstCodec;

#[derive(Message, Clone)]
struct Transport {
    #[prost(int32, tag = "1")]
    channel: i32,
    #[prost(string, tag = "2")]
    handle: String,
}

#[derive(Message, Clone)]
struct Format {
    #[prost(int32, tag = "1")]
    format: i32,
    #[prost(uint32, tag = "3")]
    width: u32,
    #[prost(uint32, tag = "4")]
    height: u32,
    #[prost(message, optional, tag = "6")]
    transport: Option<Transport>,
}

#[derive(Message, Clone)]
struct Image {
    #[prost(message, optional, tag = "1")]
    format: Option<Format>,
    #[prost(bytes = "vec", tag = "4")]
    inline: Vec<u8>,
}

#[derive(Message, Clone)]
struct Touch {
    #[prost(uint32, tag = "1")]
    x: u32,
    #[prost(uint32, tag = "2")]
    y: u32,
    #[prost(uint32, tag = "4")]
    pressure: u32,
}

#[derive(Message, Clone)]
struct Event {
    #[prost(message, repeated, tag = "1")]
    touches: Vec<Touch>,
}

pub struct Native {
    client: Grpc<Channel>,
    stream: Streaming<Image>,
    region: NamedTempFile,
    check: Vec<u8>,
    auth: Option<tonic::metadata::AsciiMetadataValue>,
}

impl Native {
    pub async fn open(port: u16, token: Option<&str>) -> Result<Self> {
        let endpoint = Channel::from_shared(format!("http://127.0.0.1:{port}"))?;
        let mut client = Grpc::new(endpoint.connect().await?);
        let region = NamedTempFile::new()?;
        region.as_file().set_len(BYTES as u64)?;
        let path = region
            .path()
            .to_str()
            .context("Expected UTF-8 temp path")?
            .replace('\\', "/");
        let handle = format!("file:///{}", path.trim_start_matches('/'));
        let mut request = Request::new(Format {
            format: 2,
            width: WIDTH as u32,
            height: HEIGHT as u32,
            transport: Some(Transport { channel: 1, handle }),
        });
        let auth = token
            .map(|s| format!("Bearer {s}").parse::<tonic::metadata::AsciiMetadataValue>())
            .transpose()?;
        if let Some(mut value) = auth.clone() {
            value.set_sensitive(true);
            request.metadata_mut().insert("authorization", value);
        }
        client.ready().await?;
        let stream = client
            .server_streaming(
                request,
                PathAndQuery::from_static(
                    "/android.emulation.control.EmulatorController/streamScreenshot",
                ),
                ProstCodec::default(),
            )
            .await?
            .into_inner();
        Ok(Self {
            client,
            stream,
            region,
            check: vec![0; BYTES],
            auth,
        })
    }

    pub async fn read(&mut self, rgb: &mut [u8]) -> Result<()> {
        loop {
            let msg = self.stream.message().await?.context("End of stream")?;
            let fmt = msg.format.context("Missing format")?;
            ensure!(
                msg.inline.is_empty()
                    && fmt.format == 2
                    && (fmt.width as usize, fmt.height as usize) == (WIDTH, HEIGHT),
                "Expected RGB888 MMAP {WIDTH}x{HEIGHT}"
            );
            // No producer lock. Discard frames that changed between the two positional reads.
            for buf in [&mut *rgb, &mut self.check[..]] {
                self.region.rewind()?;
                self.region.read_exact(buf)?;
            }
            if rgb == self.check {
                return Ok(());
            }
        }
    }

    pub async fn touch(&mut self, pressure: u32) -> Result<()> {
        self.client.ready().await?;
        let mut request = Request::new(Event {
            touches: vec![Touch {
                x: WIDTH as u32 / 2,
                y: HEIGHT as u32 / 2,
                pressure,
            }],
        });
        if let Some(mut value) = self.auth.clone() {
            value.set_sensitive(true);
            request.metadata_mut().insert("authorization", value);
        }
        let _: tonic::Response<()> = self
            .client
            .unary(
                request,
                PathAndQuery::from_static(
                    "/android.emulation.control.EmulatorController/sendTouch",
                ),
                ProstCodec::default(),
            )
            .await?;
        Ok(())
    }
}
