//! Scripted loopback protocol only. A successful inspection consumes exactly
//! GET tags, POST show for the selected ID, GET tags.
use super::*;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

const ID: &str = "studio/test-model:tiny";
const SECRET: &str = "private-marker";

fn pin() -> Pin {
    Pin {
        id: ID.into(),
        digest: format!("sha256:{}", "a".repeat(64)),
    }
}

fn tags() -> Value {
    json!({"models":[{"name":ID,"model":ID,"digest":"a".repeat(64)}]})
}

fn options() -> Settings {
    Settings {
        temperature: Some(0.0),
        num_ctx: Some(512),
        num_predict: Some(32),
        seed: Some(42),
    }
}

fn reply(body: Value) -> String {
    raw_reply(&body.to_string())
}

fn raw_reply(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

struct Server {
    listener: TcpListener,
    client: Ollama,
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api/generate", listener.local_addr().unwrap());
        let client = Ollama::new(&url, Duration::from_secs(3)).unwrap();
        Self { listener, client }
    }

    async fn serve(&self, responses: Vec<String>) {
        for (index, response) in responses.into_iter().enumerate() {
            let (socket, _) = self.listener.accept().await.unwrap();
            let mut stream = BufReader::new(socket);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            let show = index == 1;
            assert_eq!(
                line.trim(),
                if show {
                    "POST /api/show HTTP/1.1"
                } else {
                    "GET /api/tags HTTP/1.1"
                }
            );
            let mut length = 0;
            loop {
                line.clear();
                assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                assert!(!lower.starts_with("authorization:"));
                if let Some(n) = lower.strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            if show {
                let mut body = vec![0; length];
                stream.read_exact(&mut body).await.unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&body).unwrap(),
                    json!({"model":ID})
                );
            } else {
                assert_eq!(length, 0);
            }
            stream
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
        }
    }

    async fn run<T>(
        &self,
        responses: Vec<String>,
        check: impl std::future::Future<Output = T>,
    ) -> T {
        tokio::time::timeout(Duration::from_secs(5), async {
            let ((), result) = tokio::join!(self.serve(responses), check);
            result
        })
        .await
        .expect("client and script disagreed on the request count")
    }
}

#[tokio::test]
async fn lists_only_installed_local_pins_in_server_order() {
    let server = Server::start().await;
    let mut listing = tags();
    let models = listing["models"].as_array_mut().unwrap();
    models.push(json!({"name":"hosted:7b-CLOUD","digest":"b".repeat(64)}));
    models.push(json!({"name":"alias:1","remote_host":SECRET,"digest":"b".repeat(64)}));
    models.push(json!({"name":"alias:2","remote_model":SECRET,"digest":"b".repeat(64)}));
    models.push(json!({"name":"another:latest","digest":pin().digest}));
    let pins = server
        .run(vec![reply(listing)], server.client.installed())
        .await
        .unwrap();
    assert_eq!(
        pins,
        vec![
            pin(),
            Pin {
                id: "another:latest".into(),
                ..pin()
            }
        ]
    );
    let empty = server
        .run(vec![reply(json!({"models":[]}))], server.client.installed())
        .await
        .unwrap();
    assert!(empty.is_empty());
}

#[tokio::test]
async fn rejects_positional_and_duplicate_catalog_fields() {
    let server = Server::start().await;
    let positional = json!({"models":[[ID, ID, pin().digest, null, null]]});
    let duplicate = format!(
        r#"{{"models":[{{"name":"{ID}","name":"{ID}","digest":"{}"}}]}}"#,
        pin().digest
    );
    for response in [reply(positional), raw_reply(&duplicate)] {
        let result = server.run(vec![response], server.client.installed()).await;
        assert_eq!(result, Err(Error::Invalid));
    }
}

#[tokio::test]
async fn rejects_server_authorities_but_accepts_numeric_model_tags() {
    let server = Server::start().await;
    let address = server.listener.local_addr().unwrap().to_string();
    let numeric =
        json!({"name":"example3.5:1","digest":pin().digest,"details":{"family":"example"}});
    let listing =
        json!({"models":[numeric,{"name":address,"model":address,"digest":pin().digest}]});
    let result = server
        .run(vec![reply(listing)], server.client.installed())
        .await;
    assert!(matches!(result, Err(Error::Invalid)));

    for id in [
        address.as_str(),
        "LOCALHOST:1234",
        "10.0.0.1:1234",
        "127.1:1234",
        "[::1]:1234",
    ] {
        let saved = Pin {
            id: id.into(),
            ..pin()
        };
        assert_eq!(saved.validate(), Err(Error::Pin));
    }

    let listing = json!({"models":[numeric]});
    let pins = server
        .run(vec![reply(listing)], server.client.installed())
        .await
        .unwrap();
    assert_eq!(
        pins,
        vec![Pin {
            id: "example3.5:1".into(),
            ..pin()
        }]
    );
    assert!(!serde_json::to_string(&pins).unwrap().contains(&address));
}

#[tokio::test]
async fn rejects_private_hosts_in_discovered_and_saved_model_paths() {
    let server = Server::start().await;
    let host = server.listener.local_addr().unwrap().ip();
    for id in [
        format!("{host}/library/test:latest"),
        format!("studio/{}", server.listener.local_addr().unwrap()),
        "studio/localhost:11434".into(),
        "studio/LOCALHOST./model:latest".into(),
        "studio/127.1/model:7".into(),
        "studio/library/0x7f000001:tiny".into(),
        "studio/10.0.0.1:tiny".into(),
        "studio/192.168.0.1/model:latest".into(),
        "LOCALHOST./model:7".into(),
        "localhost:tiny".into(),
        "127.1/model:tiny".into(),
        "0x7f000001/model:7".into(),
        "10.0.0.1/model:latest".into(),
        "192.168.0.1:tiny".into(),
        "172.16.0.1/library/model:7".into(),
    ] {
        let listing = json!({"models":[{"name":id,"model":id,"digest":pin().digest}]});
        let result = server
            .run(vec![reply(listing)], server.client.installed())
            .await;
        assert_eq!(result, Err(Error::Invalid));
        assert_eq!(Pin { id, ..pin() }.validate(), Err(Error::Pin));
    }

    for id in ["studio/example3.5:7", "studio/model3.5:11434"] {
        let listing = json!({"models":[{"name":id,"model":id,"digest":pin().digest}]});
        let pins = server
            .run(vec![reply(listing)], server.client.installed())
            .await
            .unwrap();
        assert_eq!(
            pins,
            [Pin {
                id: id.into(),
                ..pin()
            }]
        );
        assert!(pins[0].validate().is_ok());
    }
}

#[tokio::test]
async fn binds_exact_model_and_separates_defaults_from_requested_options() {
    let server = Server::start().await;
    let show = json!({
        "model":ID, "digest":"a".repeat(64),
        "capabilities":["completion","tools","thinking","future"],
        "model_info":{"general.architecture":"tiny","tiny.context_length":2048,"other.context_length":1},
        "parameters":"temperature  0.75\nseed -1\nnum_ctx 1024\nnum_predict -1\nstop private-marker",
        "template":SECRET,"modelfile":SECRET,"system":SECRET
    });
    let checked = server
        .run(
            vec![reply(tags()), reply(show), reply(tags())],
            server.client.inspect(&pin(), options(), true),
        )
        .await
        .unwrap();
    assert!(checked.tools && checked.thinking);
    assert_eq!(checked.context_limit, Some(2048));
    assert_eq!(
        checked.identity(),
        ModelIdentity::Known {
            provider: "ollama".into(),
            model: ID.into(),
            digest: pin().digest
        }
    );
    assert_eq!(
        serde_json::to_value(&checked.defaults).unwrap(),
        json!({"temperature":0.75,"seed":-1,"num_ctx":1024,"num_predict":-1})
    );
    assert_eq!(
        serde_json::to_value(&checked.options).unwrap(),
        json!({"temperature":0.0,"seed":42,"num_ctx":512,"num_predict":32})
    );
    assert_eq!(
        serde_json::to_value(&checked.pin).unwrap(),
        json!({"id":ID,"digest":pin().digest})
    );
    assert!(!format!("{checked:?}").contains(SECRET));
}

#[tokio::test]
async fn rejects_missing_or_changed_model_before_and_during_inspection() {
    let server = Server::start().await;
    let changed = json!({"models":[{"name":ID,"digest":"b".repeat(64)}]});
    let other = json!({"models":[{"name":"studio/test-model:latest","digest":pin().digest}]});
    for (listing, expected) in [(changed, Error::Changed), (other, Error::Missing)] {
        for during in [false, true] {
            let mut script = Vec::new();
            if during {
                script.extend([reply(tags()), reply(json!({"capabilities":["completion"]}))]);
            }
            script.push(reply(listing.clone()));
            let err = server
                .run(script, server.client.inspect(&pin(), options(), false))
                .await
                .unwrap_err();
            assert_eq!(err, expected);
        }
    }
}

#[tokio::test]
async fn refuses_remote_unsupported_or_malformed_show_without_downgrading() {
    let server = Server::start().await;
    let text = json!({"capabilities":["completion"]});
    for (show, expected) in [
        (text.clone(), Error::Tools),
        (
            json!({"model":"other:1","capabilities":["completion","tools"]}),
            Error::Changed,
        ),
        (
            json!({"digest":"b".repeat(64),"capabilities":["completion","tools"]}),
            Error::Changed,
        ),
        (
            json!({"capabilities":["tools","embedding"]}),
            Error::Completion,
        ),
        (
            json!({"capabilities":["completion","tools"],"remote_host":SECRET}),
            Error::Cloud,
        ),
        (
            json!({"capabilities":["completion","tools"],"remote_model":SECRET}),
            Error::Cloud,
        ),
        (
            json!({"capabilities":["completion","tools"],"parameters":"temperature NaN"}),
            Error::Invalid,
        ),
        (
            json!({"capabilities":["completion","tools"],"model_info":{"general.architecture":"x","x.context_length":256}}),
            Error::Settings,
        ),
        (json!({"capabilities":"tools"}), Error::Invalid),
        (json!({}), Error::Invalid),
        (
            json!({"error":SECRET,"capabilities":["completion","tools"]}),
            Error::Provider,
        ),
    ] {
        let err = server
            .run(
                vec![reply(tags()), reply(show)],
                server.client.inspect(&pin(), options(), true),
            )
            .await
            .unwrap_err();
        assert_eq!(err, expected);
        assert!(!format!("{err:?} {err}").contains(SECRET));
    }
    let checked = server
        .run(
            vec![reply(tags()), reply(text), reply(tags())],
            server.client.inspect(&pin(), options(), false),
        )
        .await
        .unwrap();
    assert!(!checked.tools);
}

#[tokio::test]
async fn rejects_duplicate_model_metadata_before_applying_context_limits() {
    let server = Server::start().await;
    for fields in [
        r#""general.architecture":"tiny","tiny.context_length":256,"tiny.context_length":2048"#,
        r#""general.architecture":"tiny","tiny.context_length":2048,"tiny.context_length":256"#,
        r#""general.architecture":"tiny","general.architecture":"other","tiny.context_length":256"#,
        r#""general.architecture":"other","general.architecture":"tiny","tiny.context_length":256"#,
        r#""extra":null,"extra":null"#,
    ] {
        let body =
            format!(r#"{{"capabilities":["completion","tools"],"model_info":{{{fields}}}}}"#);
        let err = server
            .run(
                vec![reply(tags()), raw_reply(&body)],
                server.client.inspect(&pin(), options(), true),
            )
            .await
            .unwrap_err();
        assert_eq!(err, Error::Invalid);
    }

    let show = json!({
        "capabilities":["completion","tools"],
        "model_info":{"general.architecture":"tiny","tiny.context_length":512,"extra":[1,2]}
    });
    let checked = server
        .run(
            vec![reply(tags()), reply(show), reply(tags())],
            server.client.inspect(&pin(), options(), true),
        )
        .await
        .unwrap();
    assert_eq!(checked.context_limit, Some(512));
}

#[tokio::test]
async fn rejects_invalid_catalog_and_redacts_provider_failures() {
    let server = Server::start().await;
    let entry = tags()["models"][0].clone();
    for (response, expected) in [
        (reply(json!({"models":[entry,entry]})), Error::Invalid),
        (
            reply(json!({"models":[{"name":ID,"model":"other:1","digest":pin().digest}]})),
            Error::Invalid,
        ),
        (
            reply(json!({"models":[{"name":ID,"digest":"abc"}]})),
            Error::Invalid,
        ),
        (reply(json!({"models":[{"name":ID}]})), Error::Invalid),
        (reply(json!({"models":null})), Error::Invalid),
        (reply(json!([[]])), Error::Invalid),
        (reply(json!({"error":SECRET})), Error::Provider),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n{".into(),
            Error::Invalid,
        ),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 80\r\n\r\n{".into(),
            Error::Transport,
        ),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 5000000\r\n\r\n".into(),
            Error::TooLarge,
        ),
        (
            format!("HTTP/1.1 302 Found\r\nLocation: /{SECRET}\r\n\r\n"),
            Error::Status(302),
        ),
        (
            format!("HTTP/1.1 503 {SECRET}\r\n\r\n{SECRET}"),
            Error::Status(503),
        ),
    ] {
        let err = server
            .run(vec![response], server.client.installed())
            .await
            .unwrap_err();
        assert_eq!(err, expected);
        let message = format!("{err} {err:?}");
        assert!(!message.contains(SECRET) && !message.contains("127.0.0.1"));
    }
}

#[tokio::test]
async fn enforces_stream_limit_and_timeout() {
    let server = Server::start().await;
    let response =
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n2\r\n{}\r\n0\r\n\r\n";
    let err = server
        .run(
            vec![response.into()],
            server.client.request::<Value>("/api/tags", None, 3),
        )
        .await
        .unwrap_err();
    assert_eq!(err, Error::TooLarge);
    // Keep the listener open without sending a response.
    let url = format!("http://{}", server.listener.local_addr().unwrap());
    let client = Ollama::new(&url, Duration::from_millis(50)).unwrap();
    assert_eq!(client.installed().await.unwrap_err(), Error::Timeout);
}

#[test]
fn rejects_unsafe_configuration_before_contact() {
    for endpoint in [
        "https://ollama.com",
        "http://public.invalid",
        "http://8.8.8.8",
        "http://user:private-marker@localhost",
        "http://localhost?token=private-marker",
        "http://localhost#private-marker",
        "http://localhost/api/pull",
        "ftp://localhost",
    ] {
        assert_eq!(local_server(endpoint).unwrap_err(), Error::Endpoint);
    }
    for endpoint in [
        "http://localhost",
        "http://[::1]/api/chat",
        "https://192.168.0.1/api/generate",
    ] {
        assert!(local_server(endpoint).is_ok());
    }
    assert!(matches!(
        Ollama::new("http://localhost", Duration::ZERO),
        Err(Error::Settings)
    ));
    assert!(serde_json::from_value::<Settings>(json!({"endpoint":SECRET})).is_err());
    assert!(
        serde_json::from_value::<Pin>(json!({"id":ID,"digest":pin().digest,"token":SECRET}))
            .is_err()
    );
    assert_eq!(
        Pin {
            id: "model:cloud".into(),
            ..pin()
        }
        .validate(),
        Err(Error::Cloud)
    );
    for id in [
        "model",
        "model:",
        "/model:tiny",
        "name:tiny\n",
        "model:tiny@private-marker",
    ] {
        assert_eq!(
            Pin {
                id: id.into(),
                ..pin()
            }
            .validate(),
            Err(Error::Pin)
        );
    }
    assert_eq!(
        Pin {
            digest: "a".repeat(64),
            ..pin()
        }
        .validate(),
        Err(Error::Pin)
    );
    for bad in [
        Settings::default(),
        Settings {
            temperature: Some(f32::INFINITY),
            ..options()
        },
        Settings {
            num_ctx: Some(0),
            ..options()
        },
        Settings {
            num_predict: Some(-1),
            ..options()
        },
        Settings {
            num_predict: Some(513),
            ..options()
        },
    ] {
        assert_eq!(bad.validate(), Err(Error::Settings));
    }
}
