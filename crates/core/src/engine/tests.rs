use super::*;
use bedrust_auth::crypto::{
    derive_aes256_key, encode_spki_verifying_key, parse_spki_ecdh_key, parse_spki_verifying_key,
    sign_es384_jwt, verify_es384_jwt,
};
use bedrust_auth::{base64_decode, build_unsigned_jwt, parse_jwt_segments};
use bedrust_net::raknet::connected::{default_internal_addresses, ConnectedPacket};
use bedrust_net::raknet::offline::OfflinePacket;
use bedrust_net::raknet::reliability::{Datagram, FragmentReassembler, Frame, Reliability};
use bedrust_net::raknet::RAKNET_PROTOCOL_VERSION;
use bedrust_net::UdpTransport;
use bedrust_protocol::{
    ClientToServerHandshakePacket, CommandRequestPacket, LoginPacket, MovePlayerPacket,
    RequestNetworkSettingsPacket, ResourcePackClientResponsePacket, UpdateBlockPacket,
};
use p384::ecdsa::{SigningKey, VerifyingKey};
use rand_core::OsRng;
use std::collections::HashSet;
use std::net::UdpSocket;

struct MockBedrockClient {
    sock: UdpSocket,
    server_addr: SocketAddr,
    seq: u32,
    cipher: Option<BedrockCipher>,
    reassembler: FragmentReassembler,
    seen_seqs: HashSet<u32>,
}

impl MockBedrockClient {
    fn new(server_addr: SocketAddr) -> Self {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        Self {
            sock,
            server_addr,
            seq: 0,
            cipher: None,
            reassembler: FragmentReassembler::new(32, 64, 1024 * 1024, Duration::from_secs(5)),
            seen_seqs: HashSet::new(),
        }
    }

    fn send_reliable(&mut self, payload: Vec<u8>) {
        let seq = self.seq;
        self.seq += 1;
        let dgram = Datagram {
            flags: 0x84,
            sequence_number: seq,
            frames: vec![Frame {
                reliability: Reliability::ReliableOrdered,
                reliable_index: Some(seq),
                sequenced_index: None,
                ordered_index: Some(seq),
                order_channel: Some(0),
                split: None,
                payload,
            }],
        };
        self.sock
            .send_to(&dgram.encode(2048).unwrap(), self.server_addr)
            .unwrap();
    }

    fn send_game_packet(&mut self, pkt: BedrockPacket, comp: Option<CompressionAlgorithm>) {
        let cfg = BatchConfig::default();
        let raw = PacketBatch {
            packets: vec![pkt.encode(4096).unwrap()],
        }
        .encode(comp, cfg)
        .unwrap();
        let wire = if let Some(cipher) = &mut self.cipher {
            let mut out = Vec::with_capacity(raw.len() + 8);
            out.push(GAME_PACKET_WRAPPER_ID);
            out.extend_from_slice(&cipher.encrypt_packet(&raw[1..]));
            out
        } else {
            raw
        };
        self.send_reliable(wire);
    }

    fn recv_next_payload(&mut self) -> Vec<u8> {
        let mut buf = [0u8; 65535];
        let now = Instant::now();
        loop {
            let (n, _) = self.sock.recv_from(&mut buf).unwrap();
            if (0x80..=0x8f).contains(&buf[0]) {
                let dgram = Datagram::decode(&buf[..n]).unwrap();
                if !self.seen_seqs.insert(dgram.sequence_number) {
                    continue;
                }
                for frame in dgram.frames {
                    let done = if let Some(split) = &frame.split {
                        self.reassembler.insert(split, frame.payload, now).unwrap()
                    } else {
                        Some(frame.payload)
                    };
                    if let Some(payload) = done {
                        return payload;
                    }
                }
            }
        }
    }

    fn recv_game_packets(&mut self, has_compression: bool) -> Vec<BedrockPacket> {
        let raw = self.recv_next_payload();
        assert_eq!(raw[0], GAME_PACKET_WRAPPER_ID);
        let plain = if let Some(cipher) = &mut self.cipher {
            let dec = cipher.decrypt_packet(&raw[1..]).unwrap();
            let mut out = Vec::with_capacity(dec.len() + 1);
            out.push(GAME_PACKET_WRAPPER_ID);
            out.extend_from_slice(&dec);
            out
        } else {
            raw
        };
        let batch = PacketBatch::decode(&plain, has_compression, BatchConfig::default()).unwrap();
        batch
            .packets
            .iter()
            .map(|p| BedrockPacket::decode(p).unwrap().1)
            .collect()
    }

    fn complete_raknet_and_encrypted_login(
        &mut self,
        engine: &mut ServerEngine<UdpTransport>,
        root_sk: &SigningKey,
        root_b64: &str,
        name: &str,
        uuid: &str,
        guid: u64,
    ) {
        let mut buf = [0u8; 2048];
        let req1 = OfflinePacket::OpenConnectionRequest1 {
            protocol_version: RAKNET_PROTOCOL_VERSION,
            mtu_size: 1400,
        };
        self.sock
            .send_to(&req1.encode(1500).unwrap(), self.server_addr)
            .unwrap();
        engine.tick_once().unwrap();
        let _ = self.sock.recv_from(&mut buf).unwrap();

        let req2 = OfflinePacket::OpenConnectionRequest2 {
            server_addr: self.server_addr,
            mtu_size: 1400,
            client_guid: guid,
        };
        self.sock
            .send_to(&req2.encode(256).unwrap(), self.server_addr)
            .unwrap();
        engine.tick_once().unwrap();
        let _ = self.sock.recv_from(&mut buf).unwrap();

        self.send_reliable(
            ConnectedPacket::ConnectionRequest {
                client_guid: guid,
                request_time: 100,
                use_security: false,
            }
            .encode(128)
            .unwrap(),
        );
        engine.tick_once().unwrap();
        let _ = self.recv_next_payload();

        self.send_reliable(
            ConnectedPacket::NewIncomingConnection {
                server_addr: self.server_addr,
                internal_ids: default_internal_addresses(),
                ping_time: 100,
                pong_time: 105,
            }
            .encode(512)
            .unwrap(),
        );
        engine.tick_once().unwrap();

        // RequestNetworkSettings -> NetworkSettings (Zlib)
        self.send_game_packet(
            BedrockPacket::RequestNetworkSettings(RequestNetworkSettingsPacket {
                client_protocol_version: 766,
            }),
            None,
        );
        engine.tick_once().unwrap();
        let pkts = self.recv_game_packets(false);
        assert!(matches!(pkts[0], BedrockPacket::NetworkSettings(_)));

        // Signed ES384 Login -> ServerToClientHandshake
        let client_sk = SigningKey::random(&mut OsRng);
        let client_vk = VerifyingKey::from(&client_sk);
        let client_b64 = encode_spki_verifying_key(&client_vk).unwrap();

        let link = sign_es384_jwt(
            root_sk,
            &format!(r#"{{"alg":"ES384","x5u":"{}"}}"#, root_b64),
            &format!(
                r#"{{"identityPublicKey":"{}","extraData":{{"displayName":"{}","identity":"{}","XUID":"1001"}}}}"#,
                client_b64, name, uuid
            ),
        );
        let client_jwt = sign_es384_jwt(
            &client_sk,
            &format!(r#"{{"alg":"ES384","x5u":"{}"}}"#, client_b64),
            r#"{"ClientRandomId":1}"#,
        );

        self.send_game_packet(
            BedrockPacket::Login(LoginPacket {
                client_protocol_version: 766,
                chain_data_json: format!(r#"{{"chain":["{}"]}}"#, link),
                client_data_jwt: client_jwt,
            }),
            Some(CompressionAlgorithm::Zlib),
        );
        engine.tick_once().unwrap();

        let hs_pkts = self.recv_game_packets(true);
        let server_jwt = match &hs_pkts[0] {
            BedrockPacket::ServerToClientHandshake(s) => s.jwt.clone(),
            other => panic!("expected ServerToClientHandshake, got {:?}", other),
        };

        // Derive matching AES-256-CTR cipher on client
        let (hdr, pay) = parse_jwt_segments(&server_jwt).unwrap();
        let x5u = extract_field(&hdr, "x5u");
        let salt_b64 = extract_field(&pay, "salt");
        verify_es384_jwt(&server_jwt, &parse_spki_verifying_key(&x5u).unwrap()).unwrap();
        let salt: [u8; 16] = base64_decode(&salt_b64).unwrap().try_into().unwrap();
        let server_pub = parse_spki_ecdh_key(&x5u).unwrap();
        let client_secret = p384::SecretKey::from_slice(&client_sk.to_bytes()).unwrap();
        let shared =
            p384::ecdh::diffie_hellman(client_secret.to_nonzero_scalar(), server_pub.as_affine());
        let key = derive_aes256_key(&salt, shared.raw_secret_bytes().as_slice());
        self.cipher = Some(BedrockCipher::new(key));

        // Encrypted ClientToServerHandshake -> LoginSuccess + ResourcePacksInfo
        self.send_game_packet(
            BedrockPacket::ClientToServerHandshake(ClientToServerHandshakePacket),
            Some(CompressionAlgorithm::Zlib),
        );
        engine.tick_once().unwrap();
        let login_pkts = self.recv_game_packets(true);
        assert!(matches!(
            login_pkts[0],
            BedrockPacket::PlayStatus(PlayStatusPacket {
                status: PlayStatus::LoginSuccess
            })
        ));

        // ResourcePacks HaveAllPacks -> Stack -> Completed -> StartGame + Chunk + PlayerSpawn
        self.send_game_packet(
            BedrockPacket::ResourcePackClientResponse(ResourcePackClientResponsePacket {
                status: ResourcePackResponseStatus::HaveAllPacks,
                pack_ids: vec![],
            }),
            Some(CompressionAlgorithm::Zlib),
        );
        engine.tick_once().unwrap();
        let _ = self.recv_game_packets(true);

        self.send_game_packet(
            BedrockPacket::ResourcePackClientResponse(ResourcePackClientResponsePacket {
                status: ResourcePackResponseStatus::Completed,
                pack_ids: vec![],
            }),
            Some(CompressionAlgorithm::Zlib),
        );
        engine.tick_once().unwrap();
        let start_pkts = self.recv_game_packets(true);
        assert!(start_pkts
            .iter()
            .any(|p| matches!(p, BedrockPacket::StartGame(_))));

        // RequestChunkRadius -> CraftingData + CreativeContent + Chunks + PlayerSpawn
        self.send_game_packet(
            BedrockPacket::RequestChunkRadius(bedrust_protocol::RequestChunkRadiusPacket {
                chunk_radius: 4,
                max_radius: 8,
            }),
            Some(CompressionAlgorithm::Zlib),
        );
        engine.tick_once().unwrap();
        let mut got_spawn = false;
        let mut got_creative = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while (!got_spawn || !got_creative) && Instant::now() < deadline {
            for pkt in self.recv_game_packets(true) {
                if let BedrockPacket::CreativeContent(cc) = &pkt {
                    let ids: Vec<i32> = cc.items.iter().map(|i| i.network_id).collect();
                    assert_eq!(cc.groups.len(), 3);
                    assert_eq!(
                        &ids[..3],
                        &[
                            bedrust_block::BLOCK_BEDROCK as i32,
                            bedrust_block::BLOCK_DIRT as i32,
                            bedrust_block::BLOCK_GRASS as i32,
                        ],
                        "CreativeContent must start with Bedrock, Dirt, Grass"
                    );
                    assert!(ids.contains(&(bedrust_block::BLOCK_STONE as i32)));
                    assert!(ids.contains(&(bedrust_block::BLOCK_COBBLESTONE as i32)));
                    assert!(ids.contains(&(bedrust_block::BLOCK_OAK_PLANKS as i32)));
                    assert!(ids.contains(&(bedrust_block::BLOCK_GLOWSTONE as i32)));
                    assert!(ids.contains(&(bedrust_item::ITEM_BONE_MEAL as i32)));
                    assert!(!ids.contains(&(bedrust_block::BLOCK_AIR as i32)));
                    assert!(!ids.contains(&(bedrust_block::BLOCK_WATER as i32)));
                    got_creative = true;
                }
                if matches!(
                    pkt,
                    BedrockPacket::PlayStatus(PlayStatusPacket {
                        status: PlayStatus::PlayerSpawn
                    })
                ) {
                    got_spawn = true;
                }
            }
        }
        assert!(
            got_creative,
            "CreativeContent must arrive before PlayerSpawn"
        );
        assert!(
            got_spawn,
            "PlayerSpawn must arrive after RequestChunkRadius"
        );
    }
}

fn extract_field(json: &str, key: &str) -> String {
    let needle = format!("\"{}\":\"", key);
    let idx = json.find(&needle).unwrap() + needle.len();
    let rest = &json[idx..];
    let end = rest.find('"').unwrap();
    rest[..end].to_string()
}

#[test]
fn tick_scheduler_tracks_20tps_intervals() {
    let mut sched = TickScheduler::new(20);
    let t0 = Instant::now();
    assert!(!sched.poll_tick(t0 + Duration::from_millis(10)));
    assert!(sched.poll_tick(t0 + Duration::from_millis(60)));
    assert_eq!(sched.tick_count(), 1);
}

#[test]
fn end_to_end_live_udp_two_client_encrypted_multiplayer_chat_move_cmd_and_block() {
    let root_sk = SigningKey::random(&mut OsRng);
    let root_vk = VerifyingKey::from(&root_sk);
    let root_b64 = encode_spki_verifying_key(&root_vk).unwrap();

    let cfg = ServerConfig {
        bind_address: "127.0.0.1:0".to_string(),
        ..Default::default()
    };
    let bind_addr = cfg.validate().unwrap();

    let transport = UdpTransport::bind(bind_addr).unwrap();
    let mut engine =
        ServerEngine::with_root_key(transport, cfg, AuthMode::XboxLiveVerified, root_b64.clone())
            .unwrap();
    let store_dir = std::env::temp_dir().join("bedrust_engine_persist_test_v1");
    let _ = std::fs::remove_dir_all(&store_dir);
    engine.set_storage(FileChunkStore::open(&store_dir).unwrap());
    let server_addr = engine.local_addr().unwrap();

    let mut alice = MockBedrockClient::new(server_addr);
    let mut bob = MockBedrockClient::new(server_addr);

    alice.complete_raknet_and_encrypted_login(
        &mut engine,
        &root_sk,
        &root_b64,
        "Alice",
        "0000-0001",
        0xA11C,
    );
    bob.complete_raknet_and_encrypted_login(
        &mut engine,
        &root_sk,
        &root_b64,
        "Bob",
        "0000-0002",
        0xB0B2,
    );

    // Alice receives AddPlayer for Bob over encrypted AES-256-CTR + Zlib
    let alice_join_ev = alice.recv_game_packets(true);
    assert!(matches!(
        &alice_join_ev[0],
        BedrockPacket::AddPlayer(AddPlayerPacket { username, .. }) if username == "Bob"
    ));

    // Alice sends encrypted chat -> Bob receives it
    alice.send_game_packet(
        BedrockPacket::Text(TextPacket {
            text_type: TextType::Chat,
            needs_translation: false,
            source_name: "Alice".to_string(),
            message: "Hi Bob!".to_string(),
            xuid: "1001".to_string(),
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    engine.tick_once().unwrap();
    let _ = alice.recv_game_packets(true); // Alice also receives chat broadcast
    let bob_chat = bob.recv_game_packets(true);
    assert!(matches!(
        &bob_chat[0],
        BedrockPacket::Text(TextPacket { source_name, message, .. })
            if source_name == "Alice" && message == "Hi Bob!"
    ));

    // Alice moves -> Bob receives MovePlayer
    let spawn_y = 6.5f32;
    alice.send_game_packet(
        BedrockPacket::MovePlayer(MovePlayerPacket {
            runtime_entity_id: 1,
            position: [2.0, spawn_y, 3.0],
            pitch: 0.0,
            yaw: 45.0,
            head_yaw: 45.0,
            mode: 0,
            on_ground: true,
            tick: 10,
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    engine.tick_once().unwrap();
    let bob_mv = bob.recv_game_packets(true);
    assert!(matches!(
        &bob_mv[0],
        BedrockPacket::MovePlayer(MovePlayerPacket { position, .. }) if *position == [2.0, spawn_y, 3.0]
    ));

    // Alice runs /help -> receives System TextPacket
    alice.send_game_packet(
        BedrockPacket::CommandRequest(CommandRequestPacket {
            command: "/help".to_string(),
            request_id: "r1".to_string(),
            is_internal: false,
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    engine.tick_once().unwrap();
    let cmd_reply = alice.recv_game_packets(true);
    assert!(matches!(
        &cmd_reply[0],
        BedrockPacket::Text(TextPacket { text_type: TextType::System, message, .. })
            if message.contains("/help")
    ));

    // Alice places Stone (id=2) at (1, 5, 1) -> World updates, persists to disk, & Bob receives UpdateBlock
    alice.send_game_packet(
        BedrockPacket::UpdateBlock(UpdateBlockPacket {
            x: 1,
            y: 5,
            z: 1,
            block_runtime_id: 2,
            flags: 3,
            layer: 0,
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    engine.tick_once().unwrap();
    assert_eq!(engine.world_block(1, 5, 1), 2);
    let _ = alice.recv_game_packets(true);
    let bob_blk = bob.recv_game_packets(true);
    assert!(matches!(
        &bob_blk[0],
        BedrockPacket::UpdateBlock(UpdateBlockPacket {
            x: 1,
            y: 5,
            z: 1,
            block_runtime_id: 2,
            ..
        })
    ));

    // Flush async chunk writer before verifying disk persistence across a fresh ServerEngine restart
    engine.save_world_and_all_players();
    let cfg2 = ServerConfig {
        bind_address: "127.0.0.1:0".to_string(),
        ..Default::default()
    };
    let transport2 = UdpTransport::bind(cfg2.validate().unwrap()).unwrap();
    let mut engine2 = ServerEngine::new(transport2, cfg2, AuthMode::OfflineDev).unwrap();
    engine2.set_storage(FileChunkStore::open(&store_dir).unwrap());
    assert_eq!(engine2.world_block(1, 5, 1), 2);
    let _ = std::fs::remove_dir_all(&store_dir);
}

#[test]
fn offline_dev_login_reaches_ingame_state() {
    let cfg = ServerConfig {
        bind_address: "127.0.0.1:0".to_string(),
        ..Default::default()
    };
    let bind_addr = cfg.validate().unwrap();
    let transport = UdpTransport::bind(bind_addr).unwrap();
    let mut engine = ServerEngine::new(transport, cfg, AuthMode::OfflineDev).unwrap();
    let server_addr = engine.local_addr().unwrap();

    let mut client = MockBedrockClient::new(server_addr);
    let client_addr = client.sock.local_addr().unwrap();
    let mut buf = [0u8; 2048];
    let req1 = OfflinePacket::OpenConnectionRequest1 {
        protocol_version: RAKNET_PROTOCOL_VERSION,
        mtu_size: 1400,
    };
    client
        .sock
        .send_to(&req1.encode(1500).unwrap(), server_addr)
        .unwrap();
    engine.tick_once().unwrap();
    let _ = client.sock.recv_from(&mut buf).unwrap();
    let req2 = OfflinePacket::OpenConnectionRequest2 {
        server_addr,
        mtu_size: 1400,
        client_guid: 77,
    };
    client
        .sock
        .send_to(&req2.encode(256).unwrap(), server_addr)
        .unwrap();
    engine.tick_once().unwrap();
    let _ = client.sock.recv_from(&mut buf).unwrap();
    client.send_reliable(
        ConnectedPacket::ConnectionRequest {
            client_guid: 77,
            request_time: 1,
            use_security: false,
        }
        .encode(128)
        .unwrap(),
    );
    engine.tick_once().unwrap();
    let _ = client.recv_next_payload();
    client.send_reliable(
        ConnectedPacket::NewIncomingConnection {
            server_addr,
            internal_ids: default_internal_addresses(),
            ping_time: 1,
            pong_time: 2,
        }
        .encode(512)
        .unwrap(),
    );
    engine.tick_once().unwrap();
    client.send_game_packet(
        BedrockPacket::RequestNetworkSettings(RequestNetworkSettingsPacket {
            client_protocol_version: 766,
        }),
        None,
    );
    engine.tick_once().unwrap();
    let _ = client.recv_game_packets(false);
    let tok = build_unsigned_jwt(
        r#"{"alg":"ES384"}"#,
        r#"{"extraData":{"displayName":"OfflineUser","identity":"0000-0099","XUID":"0"}}"#,
    );
    client.send_game_packet(
        BedrockPacket::Login(LoginPacket {
            client_protocol_version: 766,
            chain_data_json: format!(r#"{{"chain":["{}"]}}"#, tok),
            client_data_jwt: build_unsigned_jwt(r#"{"alg":"ES384"}"#, r#"{}"#),
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    engine.tick_once().unwrap();
    let _ = client.recv_game_packets(true);
    client.send_game_packet(
        BedrockPacket::ResourcePackClientResponse(ResourcePackClientResponsePacket {
            status: ResourcePackResponseStatus::Completed,
            pack_ids: vec![],
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    engine.tick_once().unwrap();
    let _ = client.recv_game_packets(true);
    assert_eq!(
        engine.player_state(&client_addr),
        Some(ProtocolState::InGame)
    );
}

#[test]
fn end_to_end_nethernet_webrtc_bedrock_1_26_70_login_and_spawn() {
    use bedrust_net::{
        encode_nethernet_segments, ensure_webrtc_crypto_provider, SegmentReassembler,
        DEFAULT_NETHERNET_SEGMENT_SIZE,
    };
    use bedrust_protocol::RequestChunkRadiusPacket;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use str0m::change::SdpAnswer;
    use str0m::net::{Protocol, Receive};
    use str0m::{Candidate, Event, Input, Output, RtcConfig};

    ensure_webrtc_crypto_provider();

    let root_sk = SigningKey::random(&mut OsRng);
    let root_vk = VerifyingKey::from(&root_sk);
    let root_b64 = encode_spki_verifying_key(&root_vk).unwrap();

    let cfg = ServerConfig {
        bind_address: "127.0.0.1:0".to_string(),
        transport_mode: TransportMode::Dual,
        ..Default::default()
    };
    let bind_addr = cfg.validate().unwrap();

    let transport = UdpTransport::bind(bind_addr).unwrap();
    let mut engine =
        ServerEngine::with_root_key(transport, cfg, AuthMode::XboxLiveVerified, root_b64.clone())
            .unwrap();
    let nn_addr = engine
        .nethernet_local_addr()
        .expect("Dual mode must bind NetherNet TCP listener");

    // 1. Probe GET /v1/join
    {
        let mut tcp = TcpStream::connect(nn_addr).unwrap();
        tcp.write_all(b"GET /v1/join?version=1.26.70&protocol=2259&platform=7&id=998877 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .unwrap();
        engine.tick_once().unwrap();
        let mut resp = String::new();
        tcp.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains(r#""protocol":2259"#));
        assert!(resp.contains(r#""version":"1.26.70""#));
        assert!(resp.contains(r#""gameType":0"#));
    }

    // 2. Establish WebRTC ICE + DTLS + SCTP DataChannels via POST /v1/join/998877
    let client_udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    client_udp.set_nonblocking(true).unwrap();
    let client_udp_addr = client_udp.local_addr().unwrap();

    let mut client_rtc = RtcConfig::new().build(Instant::now());
    client_rtc.add_local_candidate(Candidate::host(client_udp_addr, "udp").unwrap());
    loop {
        if matches!(client_rtc.poll_output().unwrap(), Output::Timeout(_)) {
            break;
        }
    }

    let mut sdp = client_rtc.sdp_api();
    let reliable_cid = sdp.add_channel("ReliableDataChannel".to_string());
    let _unreliable_cid = sdp.add_channel("UnreliableDataChannel".to_string());
    let (offer, pending) = sdp.apply().unwrap();
    loop {
        if matches!(client_rtc.poll_output().unwrap(), Output::Timeout(_)) {
            break;
        }
    }

    let offer_sdp = offer.to_sdp_string();
    let http_post = format!(
            "POST /v1/join/998877 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{}",
            offer_sdp.len(),
            offer_sdp
        );
    let mut tcp_post = TcpStream::connect(nn_addr).unwrap();
    tcp_post.write_all(http_post.as_bytes()).unwrap();
    engine.tick_once().unwrap();
    let mut post_resp = String::new();
    tcp_post.read_to_string(&mut post_resp).unwrap();
    assert!(post_resp.starts_with("HTTP/1.1 200 OK"));
    let (_, answer_sdp) = post_resp.split_once("\r\n\r\n").unwrap();
    assert!(answer_sdp.contains("a=identity:"));

    let answer = SdpAnswer::from_sdp_string(answer_sdp).unwrap();
    client_rtc.sdp_api().accept_answer(pending, answer).unwrap();

    let mut channel_open = false;
    let mut reassembler = SegmentReassembler::new(4 * 1024 * 1024);
    let mut inbound_batches: Vec<Vec<u8>> = Vec::new();

    let pump = |rtc: &mut str0m::Rtc,
                engine: &mut ServerEngine<UdpTransport>,
                channel_open: &mut bool,
                reassembler: &mut SegmentReassembler,
                inbound_batches: &mut Vec<Vec<u8>>| {
        let mut udp_buf = [0u8; 65_536];
        for _ in 0..8 {
            loop {
                match rtc.poll_output().unwrap() {
                    Output::Timeout(_) => break,
                    Output::Transmit(t) => {
                        let _ = client_udp.send_to(&t.contents, t.destination);
                    }
                    Output::Event(Event::ChannelOpen(cid, label)) => {
                        if cid == reliable_cid && label == "ReliableDataChannel" {
                            *channel_open = true;
                        }
                    }
                    Output::Event(Event::ChannelData(cd)) => {
                        if let Some(msg) = reassembler.push_segment(&cd.data).unwrap() {
                            inbound_batches.push(msg);
                        }
                    }
                    Output::Event(_) => {}
                }
            }
            engine.tick_once().unwrap();
            while let Ok((n, src)) = client_udp.recv_from(&mut udp_buf) {
                if let Ok(contents) = udp_buf[..n].try_into() {
                    rtc.handle_input(Input::Receive(
                        Instant::now(),
                        Receive {
                            proto: Protocol::Udp,
                            source: src,
                            destination: client_udp_addr,
                            contents,
                        },
                    ))
                    .unwrap();
                    loop {
                        match rtc.poll_output().unwrap() {
                            Output::Timeout(_) => break,
                            Output::Transmit(t) => {
                                let _ = client_udp.send_to(&t.contents, t.destination);
                            }
                            Output::Event(Event::ChannelOpen(cid, label)) => {
                                if cid == reliable_cid && label == "ReliableDataChannel" {
                                    *channel_open = true;
                                }
                            }
                            Output::Event(Event::ChannelData(cd)) => {
                                if let Some(msg) = reassembler.push_segment(&cd.data).unwrap() {
                                    inbound_batches.push(msg);
                                }
                            }
                            Output::Event(_) => {}
                        }
                    }
                }
            }
            rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
        }
    };

    let deadline = Instant::now() + Duration::from_secs(20);
    while !channel_open && Instant::now() < deadline {
        pump(
            &mut client_rtc,
            &mut engine,
            &mut channel_open,
            &mut reassembler,
            &mut inbound_batches,
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(channel_open, "ReliableDataChannel did not open");

    let send_nethernet_pkt = |rtc: &mut str0m::Rtc,
                              pkt: BedrockPacket,
                              comp: Option<CompressionAlgorithm>| {
        let encoded_with_fe = PacketBatch {
            packets: vec![pkt.encode(65_536).unwrap()],
        }
        .encode(comp, BatchConfig::default())
        .unwrap();
        // Strip leading 0xFE per NetherNet BatchHeader() == nil
        let raw_no_fe = &encoded_with_fe[1..];
        let segs = encode_nethernet_segments(raw_no_fe, DEFAULT_NETHERNET_SEGMENT_SIZE).unwrap();
        for seg in segs {
            rtc.channel(reliable_cid)
                .unwrap()
                .write(true, &seg)
                .unwrap();
            loop {
                match rtc.poll_output().unwrap() {
                    Output::Timeout(_) => break,
                    Output::Transmit(t) => {
                        let _ = client_udp.send_to(&t.contents, t.destination);
                    }
                    Output::Event(_) => {}
                }
            }
        }
    };

    let decode_nethernet_batch = |raw_no_fe: &[u8], has_comp: bool| -> Vec<BedrockPacket> {
        assert_ne!(
            raw_no_fe[0], GAME_PACKET_WRAPPER_ID,
            "NetherNet batches must not carry leading 0xFE"
        );
        let mut with_fe = Vec::with_capacity(1 + raw_no_fe.len());
        with_fe.push(GAME_PACKET_WRAPPER_ID);
        with_fe.extend_from_slice(raw_no_fe);
        let batch = PacketBatch::decode(&with_fe, has_comp, BatchConfig::default()).unwrap();
        batch
            .packets
            .iter()
            .map(|b| BedrockPacket::decode(b).unwrap().1)
            .collect()
    };

    // 3. RequestNetworkSettings(2259) -> NetworkSettings (uncompressed, no 0xFE)
    send_nethernet_pkt(
        &mut client_rtc,
        BedrockPacket::RequestNetworkSettings(RequestNetworkSettingsPacket {
            client_protocol_version: 2259,
        }),
        None,
    );
    while inbound_batches.is_empty() && Instant::now() < deadline {
        pump(
            &mut client_rtc,
            &mut engine,
            &mut channel_open,
            &mut reassembler,
            &mut inbound_batches,
        );
    }
    let ns_pkts = decode_nethernet_batch(&inbound_batches.remove(0), false);
    assert!(matches!(ns_pkts[0], BedrockPacket::NetworkSettings(_)));

    // 4. Modern 1.26.70 Login (Certificate + Token) in XboxLiveVerified mode -> LoginSuccess + ResourcePacksInfo (NO ServerToClientHandshake!)
    let client_sk = SigningKey::random(&mut OsRng);
    let client_vk = VerifyingKey::from(&client_sk);
    let client_b64 = encode_spki_verifying_key(&client_vk).unwrap();
    let cert_link = sign_es384_jwt(
        &root_sk,
        &format!(r#"{{"alg":"ES384","x5u":"{}"}}"#, root_b64),
        &format!(
            r#"{{"identityPublicKey":"{}","extraData":{{"displayName":"NetherPlayer","identity":"1111-2222","XUID":"2670"}}}}"#,
            client_b64
        ),
    );
    let modern_auth_json = format!(
        r#"{{"AuthenticationType":0,"Certificate":"{{\"chain\":[\"{}\"]}}","Token":""}}"#,
        cert_link
    );
    let client_data_jwt = sign_es384_jwt(
        &client_sk,
        &format!(r#"{{"alg":"ES384","x5u":"{}"}}"#, client_b64),
        r#"{"ClientRandomId":77}"#,
    );
    send_nethernet_pkt(
        &mut client_rtc,
        BedrockPacket::Login(LoginPacket {
            client_protocol_version: 2259,
            chain_data_json: modern_auth_json,
            client_data_jwt,
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    while inbound_batches.is_empty() && Instant::now() < deadline {
        pump(
            &mut client_rtc,
            &mut engine,
            &mut channel_open,
            &mut reassembler,
            &mut inbound_batches,
        );
    }
    let login_pkts = decode_nethernet_batch(&inbound_batches.remove(0), true);
    assert!(matches!(
        login_pkts[0],
        BedrockPacket::PlayStatus(PlayStatusPacket {
            status: PlayStatus::LoginSuccess
        })
    ));
    assert!(matches!(login_pkts[1], BedrockPacket::ResourcePacksInfo(_)));

    // 5. ResourcePacks HaveAllPacks -> Stack -> Completed -> StartGame + LevelChunk(0,0) + PlayerSpawn
    send_nethernet_pkt(
        &mut client_rtc,
        BedrockPacket::ResourcePackClientResponse(ResourcePackClientResponsePacket {
            status: ResourcePackResponseStatus::HaveAllPacks,
            pack_ids: vec![],
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    while inbound_batches.is_empty() && Instant::now() < deadline {
        pump(
            &mut client_rtc,
            &mut engine,
            &mut channel_open,
            &mut reassembler,
            &mut inbound_batches,
        );
    }
    let stack_pkts = decode_nethernet_batch(&inbound_batches.remove(0), true);
    assert!(matches!(stack_pkts[0], BedrockPacket::ResourcePackStack(_)));

    send_nethernet_pkt(
        &mut client_rtc,
        BedrockPacket::ResourcePackClientResponse(ResourcePackClientResponsePacket {
            status: ResourcePackResponseStatus::Completed,
            pack_ids: vec![],
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    while inbound_batches.is_empty() && Instant::now() < deadline {
        pump(
            &mut client_rtc,
            &mut engine,
            &mut channel_open,
            &mut reassembler,
            &mut inbound_batches,
        );
    }
    let spawn_pkts = decode_nethernet_batch(&inbound_batches.remove(0), true);
    assert!(spawn_pkts
        .iter()
        .any(|p| matches!(p, BedrockPacket::StartGame(_))));

    // 6. RequestChunkRadius(2) -> clamped to 4 -> ChunkRadiusUpdated(4) + 81 LevelChunks (9x9) + PlayerSpawn
    send_nethernet_pkt(
        &mut client_rtc,
        BedrockPacket::RequestChunkRadius(RequestChunkRadiusPacket {
            chunk_radius: 2,
            max_radius: 8,
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    let mut level_chunk_count = 0usize;
    while level_chunk_count < 81 && Instant::now() < deadline {
        pump(
            &mut client_rtc,
            &mut engine,
            &mut channel_open,
            &mut reassembler,
            &mut inbound_batches,
        );
        while !inbound_batches.is_empty() {
            let batch_pkts = decode_nethernet_batch(&inbound_batches.remove(0), true);
            level_chunk_count += batch_pkts
                .iter()
                .filter(|p| matches!(p, BedrockPacket::LevelChunk(_)))
                .count();
        }
    }
    assert_eq!(level_chunk_count, 81);
}

#[test]
fn creative_inventory_spawn_move_destroy_e2e() {
    use bedrust_protocol::{
        ItemStackRequestAction, ItemStackRequestEntry, ItemStackRequestPacket, ItemStackSlotInfo,
    };

    let root_sk = SigningKey::random(&mut OsRng);
    let root_b64 = encode_spki_verifying_key(&VerifyingKey::from(&root_sk)).unwrap();

    let cfg = ServerConfig {
        bind_address: "127.0.0.1:0".to_string(),
        transport_mode: TransportMode::RakNet,
        gamemode: "creative".to_string(),
        ..Default::default()
    };
    let bind_addr = cfg.validate().unwrap();
    let transport = UdpTransport::bind(bind_addr).unwrap();
    let mut engine =
        ServerEngine::with_root_key(transport, cfg, AuthMode::XboxLiveVerified, root_b64.clone())
            .unwrap();
    let server_addr = engine.local_addr().unwrap();

    let mut client = MockBedrockClient::new(server_addr);
    client.complete_raknet_and_encrypted_login(
        &mut engine,
        &root_sk,
        &root_b64,
        "Builder",
        "00000000-0000-0000-0000-000000000042",
        99001,
    );

    // 1. Spawn Bedrock (creative_net_id=1), Dirt (2), Grass (3) via ItemStackRequest
    for (req_id, creative_id, slot) in [(101, 1u32, 0i8), (102, 2u32, 1i8), (103, 3u32, 2i8)] {
        client.send_game_packet(
            BedrockPacket::ItemStackRequest(ItemStackRequestPacket {
                requests: vec![ItemStackRequestEntry {
                    client_request_id: req_id,
                    actions: vec![
                        ItemStackRequestAction::CraftCreative {
                            creative_item_network_id: creative_id,
                            number_of_requested_crafts: 1,
                        },
                        ItemStackRequestAction::CraftResultsDeprecated,
                        ItemStackRequestAction::Place {
                            amount: 64,
                            source: ItemStackSlotInfo {
                                container: 60, // CreatedOutputContainer
                                dynamic_id: None,
                                slot: 50,
                                stack_net_id: 0,
                            },
                            destination: ItemStackSlotInfo {
                                container: 28, // HotbarContainer
                                dynamic_id: None,
                                slot,
                                stack_net_id: 0,
                            },
                        },
                    ],
                }],
            }),
            Some(CompressionAlgorithm::Zlib),
        );
        engine.tick_once().unwrap();
        let pkts = client.recv_game_packets(true);
        let resp = pkts
            .iter()
            .find_map(|p| match p {
                BedrockPacket::ItemStackResponse(r) => Some(r),
                _ => None,
            })
            .expect("expected ItemStackResponse");
        assert_eq!(resp.responses.len(), 1);
        assert_eq!(resp.responses[0].result, 0);
        assert_eq!(resp.responses[0].client_request_id, req_id);
        let containers = resp.responses[0].containers.as_ref().unwrap();
        assert_eq!(containers[0].container, 28);
        assert_eq!(containers[0].slots[0].slot, slot);
        assert_eq!(containers[0].slots[0].amount, 64);
        assert!(containers[0].slots[0].item_stack_net_id.is_some());
    }

    let client_addr = *engine.players.keys().next().unwrap();
    {
        let player = engine
            .players
            .get(&client_addr)
            .unwrap()
            .player
            .as_ref()
            .unwrap();
        assert_eq!(
            player.inventory.get(0),
            Some(&ItemStack::new(BLOCK_BEDROCK, 64))
        );
        assert_eq!(
            player.inventory.get(1),
            Some(&ItemStack::new(BLOCK_DIRT, 64))
        );
        assert_eq!(
            player.inventory.get(2),
            Some(&ItemStack::new(BLOCK_GRASS, 64))
        );
    }

    // 2. Move Bedrock from Hotbar slot 0 to Cursor, then Destroy in Creative
    client.send_game_packet(
        BedrockPacket::ItemStackRequest(ItemStackRequestPacket {
            requests: vec![ItemStackRequestEntry {
                client_request_id: 104,
                actions: vec![
                    ItemStackRequestAction::Take {
                        amount: 64,
                        source: ItemStackSlotInfo {
                            container: 28,
                            dynamic_id: None,
                            slot: 0,
                            stack_net_id: 0,
                        },
                        destination: ItemStackSlotInfo {
                            container: 59, // CursorContainer
                            dynamic_id: None,
                            slot: 0,
                            stack_net_id: 0,
                        },
                    },
                    ItemStackRequestAction::Destroy {
                        amount: 64,
                        source: ItemStackSlotInfo {
                            container: 59,
                            dynamic_id: None,
                            slot: 0,
                            stack_net_id: 0,
                        },
                    },
                ],
            }],
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    engine.tick_once().unwrap();
    let pkts = client.recv_game_packets(true);
    let resp = pkts
        .iter()
        .find_map(|p| match p {
            BedrockPacket::ItemStackResponse(r) => Some(r),
            _ => None,
        })
        .expect("expected ItemStackResponse for destroy");
    assert_eq!(resp.responses[0].result, 0);
    assert!(engine
        .players
        .get(&client_addr)
        .unwrap()
        .player
        .as_ref()
        .unwrap()
        .inventory
        .get(0)
        .is_none());

    // 3. Switch to Survival via PluginAction::SetGameMode -> verify CraftCreative is rejected!
    engine
        .execute_plugin_action(bedrust_api::PluginAction::SetGameMode {
            player_name: "Builder".to_string(),
            gamemode: GameMode::Survival,
        })
        .unwrap();
    let gm_pkts = client.recv_game_packets(true);
    let abilities = gm_pkts
        .iter()
        .find_map(|p| match p {
            BedrockPacket::UpdateAbilities(a) => Some(a),
            _ => None,
        })
        .expect("expected UpdateAbilities on gamemode change");
    assert!(!abilities.instabuild);
    assert!(!abilities.may_fly);

    client.send_game_packet(
        BedrockPacket::ItemStackRequest(ItemStackRequestPacket {
            requests: vec![ItemStackRequestEntry {
                client_request_id: 105,
                actions: vec![ItemStackRequestAction::CraftCreative {
                    creative_item_network_id: 1,
                    number_of_requested_crafts: 1,
                }],
            }],
        }),
        Some(CompressionAlgorithm::Zlib),
    );
    engine.tick_once().unwrap();
    let reject_pkts = client.recv_game_packets(true);
    let reject_resp = reject_pkts
        .iter()
        .find_map(|p| match p {
            BedrockPacket::ItemStackResponse(r) => Some(r),
            _ => None,
        })
        .expect("expected ItemStackResponse reject");
    assert_eq!(reject_resp.responses[0].result, 1);
}
