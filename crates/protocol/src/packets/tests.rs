use super::encode::write_network_item_stack;
use super::*;
use crate::codec::ProtoWriter;
use crate::header::PacketHeader;

#[test]
fn decodes_bedrock_v2193_inventory_transaction_use_item_click_block() {
    let mut w = ProtoWriter::with_max_capacity(256);
    PacketHeader::new(ID_INVENTORY_TRANSACTION)
        .encode(&mut w)
        .unwrap();
    w.write_var_i32(0).unwrap(); // legacy_request_id
    w.write_var_u32(0).unwrap(); // legacy_set_item_slots len = 0
    w.write_var_u32(2).unwrap(); // transaction_type = ItemUse
    w.write_var_u32(0).unwrap(); // actions len = 0
    w.write_var_u32(0).unwrap(); // action_type = ClickBlock
    w.write_var_u32(0).unwrap(); // trigger_type = Unknown
    w.write_var_i32(10).unwrap(); // x
    w.write_var_i32(3).unwrap(); // y (signed VarI32 in v2193)
    w.write_var_i32(-2).unwrap(); // z
    w.write_var_u32(1).unwrap(); // face = +Y (unsigned VarU32 in v2193)
    w.write_var_i32(0).unwrap(); // hotbar_slot = 0
    w.write_var_i32(0).unwrap(); // hand = main (v2193)
    let sample_dirt = InventorySlotItem {
        network_id: 3,
        count: 1,
        block_runtime_id: 2_186_211_206,
        stack_net_id: 0,
    };
    write_network_item_stack(&mut w, Some(&sample_dirt)).unwrap(); // held_item

    let raw = w.into_bytes();
    assert_eq!(&raw[..6], &[0x1e, 0x00, 0x00, 0x02, 0x00, 0x00]);
    let (_, pkt) = BedrockPacket::decode(&raw).unwrap();
    match pkt {
        BedrockPacket::InventoryTransaction(tx) => {
            assert_eq!(
                tx.kind,
                InventoryTransactionKind::UseItemClickBlock {
                    x: 10,
                    y: 3,
                    z: -2,
                    face: 1,
                    hotbar_slot: 0,
                }
            );
        }
        other => panic!("expected InventoryTransaction, got {:?}", other),
    }

    // Real captured Bedrock 1.26.70 (proto 2259) InventoryTransaction packets for Dirt placement:
    // 1) Clicking (3, 3, 0) face +Y (1) to place Dirt at (3, 4, 0)
    let live_place_up: &[u8] = &[
        0x1e, 0x00, 0x00, 0x02, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x86, 0xdf, 0xbb, 0x92, 0x08, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x06, 0x06, 0x00,
        0x01, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x86, 0xdf, 0xbb, 0x92, 0x08, 0x0a,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0xd2, 0x06, 0x40, 0x1f,
        0xd7, 0xd3, 0x40, 0x6c, 0xb8, 0xba, 0x3e, 0x30, 0x3b, 0x74, 0x3f, 0x00, 0x00, 0x80, 0x3f,
        0x02, 0xf1, 0xfd, 0x3e, 0x86, 0xdf, 0xbb,
    ];
    match BedrockPacket::decode(live_place_up).unwrap().1 {
        BedrockPacket::InventoryTransaction(tx) => assert_eq!(
            tx.kind,
            InventoryTransactionKind::UseItemClickBlock {
                x: 3,
                y: 3,
                z: 0,
                face: 1,
                hotbar_slot: 0,
            }
        ),
        other => panic!("expected InventoryTransaction, got {:?}", other),
    }

    // 2) Clicking (4, 4, 0) face -X (4) to place Dirt at (3, 4, 0)
    let live_place_west: &[u8] = &[
        0x1e, 0x00, 0x00, 0x02, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x86, 0xdf, 0xbb, 0x92, 0x08, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x08, 0x08, 0x00,
        0x04, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x86, 0xdf, 0xbb, 0x92, 0x08, 0x0a,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xda, 0x36, 0x22, 0x40, 0xde,
        0x54, 0xd1, 0x40, 0xc6, 0xfd, 0xd0, 0x3e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x88, 0x27, 0x3d,
        0x2c, 0x9b, 0x0e, 0x3f, 0xb4, 0xd1, 0xc4,
    ];
    match BedrockPacket::decode(live_place_west).unwrap().1 {
        BedrockPacket::InventoryTransaction(tx) => assert_eq!(
            tx.kind,
            InventoryTransactionKind::UseItemClickBlock {
                x: 4,
                y: 4,
                z: 0,
                face: 4,
                hotbar_slot: 0,
            }
        ),
        other => panic!("expected InventoryTransaction, got {:?}", other),
    }

    // 3) Placing from a stack of 2+ Dirt (non-zero legacy_request_id + Some(legacy_set_item_slots))
    //    Clicking (0, 3, 1) face +Y (1) to place Dirt at (0, 4, 1)
    let live_place_stacked: &[u8] = &[
        0x1e, 0xeb, 0x1c, 0x01, 0x01, 0x1d, 0x01, 0x00, 0x02, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00,
        0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x86, 0xdf, 0xbb, 0x92, 0x08, 0x0a, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x86, 0xdf,
        0xbb, 0x92, 0x08, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x01, 0x00, 0x06, 0x02, 0x01, 0x00, 0x00, 0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x86, 0xdf,
        0xbb, 0x92, 0x08, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x32,
        0x33, 0x33, 0xbf, 0x1f, 0xd7, 0xb3, 0x40,
    ];
    match BedrockPacket::decode(live_place_stacked).unwrap().1 {
        BedrockPacket::InventoryTransaction(tx) => assert_eq!(
            tx.kind,
            InventoryTransactionKind::UseItemClickBlock {
                x: 0,
                y: 3,
                z: 1,
                face: 1,
                hotbar_slot: 0,
            }
        ),
        other => panic!("expected InventoryTransaction, got {:?}", other),
    }

    // 4) Placing from a stack of 2+ Dirt on negative X: clicking (-1, 4, 0) face +X (5) -> (0, 4, 0)
    let live_place_stacked_neg_x: &[u8] = &[
        0x1e, 0xfb, 0x1e, 0x01, 0x01, 0x1d, 0x01, 0x00, 0x02, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00,
        0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x86, 0xdf, 0xbb, 0x92, 0x08, 0x0a, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x86, 0xdf,
        0xbb, 0x92, 0x08, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x01, 0x01, 0x08, 0x00, 0x05, 0x00, 0x00, 0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x86, 0xdf,
        0xbb, 0x92, 0x08, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xab,
        0x5b, 0x08, 0x3f, 0x23, 0x7f, 0xd9, 0x40,
    ];
    match BedrockPacket::decode(live_place_stacked_neg_x).unwrap().1 {
        BedrockPacket::InventoryTransaction(tx) => assert_eq!(
            tx.kind,
            InventoryTransactionKind::UseItemClickBlock {
                x: -1,
                y: 4,
                z: 0,
                face: 5,
                hotbar_slot: 0,
            }
        ),
        other => panic!("expected InventoryTransaction, got {:?}", other),
    }

    // 5) Q-drop (Normal transaction with Container action + WorldInteraction source_type=2)
    let mut qw = ProtoWriter::with_max_capacity(256);
    PacketHeader::new(ID_INVENTORY_TRANSACTION)
        .encode(&mut qw)
        .unwrap();
    qw.write_var_i32(0).unwrap(); // legacy_request_id
    qw.write_bool(false).unwrap(); // legacy_set_item_slots = None
    qw.write_var_u32(0).unwrap(); // transaction_type = Normal
    qw.write_var_u32(2).unwrap(); // action_count = 2
                                  // Action 1: Container slot 0 (Dirt x1 -> Empty)
    qw.write_var_u32(0).unwrap(); // source_type = Container
    qw.write_bool(true).unwrap(); // container_id = Some(0)
    qw.write_var_i32(0).unwrap();
    qw.write_bool(false).unwrap(); // flags = None
    qw.write_var_u32(0).unwrap(); // slot = 0
    write_network_item_stack(&mut qw, Some(&sample_dirt)).unwrap();
    write_network_item_stack(&mut qw, None).unwrap();
    // Action 2: WorldInteraction (Empty -> Dirt x1)
    qw.write_var_u32(2).unwrap(); // source_type = WorldInteraction
    qw.write_bool(false).unwrap(); // container_id = None
    qw.write_bool(true).unwrap(); // flags = Some(0)
    qw.write_var_u32(0).unwrap();
    qw.write_var_u32(0).unwrap(); // slot = 0
    write_network_item_stack(&mut qw, None).unwrap();
    write_network_item_stack(&mut qw, Some(&sample_dirt)).unwrap();
    let qraw = qw.into_bytes();
    assert_eq!(qraw.len(), 55); // Compact NetworkItemStackDescriptorV2 with empty user_data_buffer
    match BedrockPacket::decode(&qraw).unwrap().1 {
        BedrockPacket::InventoryTransaction(tx) => match tx.kind {
            InventoryTransactionKind::ContainerActions { changes, dropped } => {
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0].window_id, 0);
                assert_eq!(changes[0].slot, 0);
                assert_eq!(dropped, Some((3, 1)));
            }
            other => panic!("expected ContainerActions with dropped, got {:?}", other),
        },
        other => panic!("expected InventoryTransaction, got {:?}", other),
    }
}

#[test]
fn roundtrip_login_resourcepacks_startgame_and_chunk() {
    let login = BedrockPacket::Login(LoginPacket {
        client_protocol_version: 766,
        chain_data_json: r#"{"chain":["a.b.c"]}"#.to_string(),
        client_data_jwt: "hdr.pay.sig".to_string(),
    });
    let (_, dec) = BedrockPacket::decode(&login.encode(1024).unwrap()).unwrap();
    assert_eq!(dec, login);

    let rp_resp = BedrockPacket::ResourcePackClientResponse(ResourcePackClientResponsePacket {
        status: ResourcePackResponseStatus::SendPacks,
        pack_ids: vec!["pack-1".to_string()],
    });
    let (_, dec) = BedrockPacket::decode(&rp_resp.encode(512).unwrap()).unwrap();
    assert_eq!(dec, rp_resp);

    let rp_done = BedrockPacket::ResourcePackClientResponse(ResourcePackClientResponsePacket {
        status: ResourcePackResponseStatus::HaveAllPacks,
        pack_ids: vec![],
    });
    let (_, dec) = BedrockPacket::decode(&rp_done.encode(512).unwrap()).unwrap();
    assert_eq!(dec, rp_done);

    let start = BedrockPacket::StartGame(StartGamePacket {
        entity_unique_id: 1,
        entity_runtime_id: 1,
        player_gamemode: 1,
        spawn_position: [0.0, 6.0, 0.0],
        pitch: 0.0,
        yaw: 0.0,
        seed: 42,
        dimension: 0,
        generator: 2,
        world_gamemode: 1,
        level_id: "bedrust-main".to_string(),
        world_name: "bedrust-core World".to_string(),
        game_version: "1.21.50".to_string(),
    });
    let (_, dec) = BedrockPacket::decode(&start.encode(1024).unwrap()).unwrap();
    assert_eq!(dec, start);

    let chunk = BedrockPacket::LevelChunk(LevelChunkPacket {
        chunk_x: -2,
        chunk_z: 3,
        dimension: 0,
        sub_chunk_count: 1,
        cache_enabled: false,
        payload: vec![8, 1, 2, 3, 4],
    });
    let (_, dec) = BedrockPacket::decode(&chunk.encode(1024).unwrap()).unwrap();
    assert_eq!(dec, chunk);
}

#[test]
fn roundtrip_multiplayer_gameplay_packets() {
    let text = BedrockPacket::Text(TextPacket {
        text_type: TextType::Chat,
        needs_translation: false,
        source_name: "Steve".to_string(),
        message: "Hello bedrust-core!".to_string(),
        xuid: "12345".to_string(),
    });
    assert_eq!(
        BedrockPacket::decode(&text.encode(256).unwrap()).unwrap().1,
        text
    );

    let mv = BedrockPacket::MovePlayer(MovePlayerPacket {
        runtime_entity_id: 2,
        position: [1.5, 6.0, -3.25],
        pitch: 10.0,
        yaw: 90.0,
        head_yaw: 90.0,
        mode: 0,
        on_ground: true,
        tick: 100,
    });
    assert_eq!(
        BedrockPacket::decode(&mv.encode(256).unwrap()).unwrap().1,
        mv
    );

    let blk = BedrockPacket::UpdateBlock(UpdateBlockPacket {
        x: -5,
        y: 4,
        z: 12,
        block_runtime_id: 4,
        flags: 3,
        layer: 0,
    });
    assert_eq!(
        BedrockPacket::decode(&blk.encode(128).unwrap()).unwrap().1,
        blk
    );

    let cmd = BedrockPacket::CommandRequest(CommandRequestPacket {
        command: "/gamemode creative".to_string(),
        request_id: "req-1".to_string(),
        is_internal: false,
    });
    assert_eq!(
        BedrockPacket::decode(&cmd.encode(256).unwrap()).unwrap().1,
        cmd
    );

    let add_p = BedrockPacket::AddPlayer(AddPlayerPacket {
        uuid: "0000-0002".to_string(),
        username: "Alex".to_string(),
        runtime_entity_id: 2,
        position: [0.0, 6.0, 0.0],
        velocity: [0.0, 0.0, 0.0],
        pitch: 0.0,
        yaw: 0.0,
        head_yaw: 0.0,
    });
    assert_eq!(
        BedrockPacket::decode(&add_p.encode(256).unwrap())
            .unwrap()
            .1,
        add_p
    );

    // Verify PlayerAuthInput with embedded Bedrock 1.26.70 ItemUseClickBlock (block placement)
    let mut w = ProtoWriter::with_max_capacity(256);
    w.write_var_u32(u32::from(ID_PLAYER_AUTH_INPUT)).unwrap();
    w.write_f32_le(15.0).unwrap(); // pitch
    w.write_f32_le(90.0).unwrap(); // yaw
    w.write_f32_le(-14.5).unwrap(); // pos.x
    w.write_f32_le(5.62).unwrap(); // pos.y
    w.write_f32_le(8.5).unwrap(); // pos.z
    w.write_f32_le(0.0).unwrap(); // move_x
    w.write_f32_le(0.0).unwrap(); // move_z
    w.write_f32_le(90.0).unwrap(); // head_yaw
    w.write_var_u32(0).unwrap(); // flag_count
    w.write_var_u32(1).unwrap(); // InputMode
    w.write_var_u32(0).unwrap(); // PlayMode
    w.write_var_i32(0).unwrap(); // InteractionModel
    w.write_f32_le(0.0).unwrap(); // InteractPitch
    w.write_f32_le(0.0).unwrap(); // InteractYaw
    w.write_var_u64(42).unwrap(); // Tick
    w.write_f32_le(0.0).unwrap(); // Delta.x
    w.write_f32_le(0.0).unwrap(); // Delta.y
    w.write_f32_le(0.0).unwrap(); // Delta.z
    w.write_bool(true).unwrap(); // has_item_inter = true
    w.write_var_i32(0).unwrap(); // legacy_request_id
    w.write_var_u32(0).unwrap(); // legacy_count
    w.write_var_u32(0).unwrap(); // action_count
    w.write_var_u32(0).unwrap(); // action_type = ClickBlock
    w.write_var_u32(1).unwrap(); // trigger_type = PlayerInput
    w.write_var_i32(-15).unwrap(); // x
    w.write_var_i32(4).unwrap(); // y (signed VarI32)
    w.write_var_i32(9).unwrap(); // z
    w.write_var_u32(1).unwrap(); // face = +Y (unsigned VarU32)
    w.write_var_i32(0).unwrap(); // hotbar_slot
    w.write_var_i32(0).unwrap(); // hand
    write_network_item_stack(&mut w, None).unwrap(); // held_item
    let decoded = BedrockPacket::decode(&w.into_bytes()).unwrap().1;
    match decoded {
        BedrockPacket::PlayerAuthInput(inp) => {
            assert_eq!(
                inp.item_use,
                Some(InventoryTransactionKind::UseItemClickBlock {
                    x: -15,
                    y: 4,
                    z: 9,
                    face: 1,
                    hotbar_slot: 0,
                })
            );
        }
        other => panic!("expected PlayerAuthInput, got {:?}", other),
    }
}

#[test]
fn creative_content_wire_layout_and_item_stack_slot_info_round_trip() {
    use crate::codec::ProtoReader;

    let pkt = BedrockPacket::CreativeContent(CreativeContentPacket {
        groups: vec![CreativeGroupEntry {
            category: 2,
            name: String::new(),
            icon_network_id: 0,
            icon_block_runtime_id: 0,
        }],
        items: vec![CreativeItemEntry {
            creative_net_id: 1,
            network_id: 7,
            block_runtime_id: -123456,
            group_index: 0,
        }],
    });
    let raw = pkt.encode(4096).unwrap();
    let mut r = ProtoReader::new(&raw);
    let hdr = PacketHeader::decode(&mut r).unwrap();
    assert_eq!(hdr.packet_id, ID_CREATIVE_CONTENT);
    // 1 anonymous group: category(2), name(""), id(0), count(0), aux(0), block_rid(0), user_data(0)
    assert_eq!(r.read_var_u32().unwrap(), 1);
    assert_eq!(r.read_u8().unwrap(), 2);
    assert_eq!(r.read_string(64).unwrap(), "");
    assert_eq!(r.read_var_i32().unwrap(), 0);
    assert_eq!(r.read_u16_le().unwrap(), 0);
    assert_eq!(r.read_var_u32().unwrap(), 0);
    assert_eq!(r.read_var_i32().unwrap(), 0);
    assert_eq!(r.read_var_u32().unwrap(), 0);
    // 1 item: creative_net_id(1), id(7), count(1), aux(0), block_rid(-123456), user_data(10 bytes), group_index(0)
    assert_eq!(r.read_var_u32().unwrap(), 1);
    assert_eq!(r.read_var_u32().unwrap(), 1);
    assert_eq!(r.read_var_i32().unwrap(), 7);
    assert_eq!(r.read_u16_le().unwrap(), 1);
    assert_eq!(r.read_var_u32().unwrap(), 0);
    assert_eq!(r.read_var_i32().unwrap(), -123456);
    assert_eq!(r.read_var_u32().unwrap(), 10);
    assert_eq!(r.read_bytes(10).unwrap(), &[0u8; 10]);
    assert_eq!(r.read_var_u32().unwrap(), 0);
    assert_eq!(r.remaining(), 0);

    // ItemStackRequestSlotInfo uses fixed 4-byte LE Int32 for stack_net_id on v2259.
    let req = BedrockPacket::ItemStackRequest(ItemStackRequestPacket {
        requests: vec![ItemStackRequestEntry {
            client_request_id: -3,
            actions: vec![
                ItemStackRequestAction::CraftCreative {
                    creative_item_network_id: 1,
                    number_of_requested_crafts: 1,
                },
                ItemStackRequestAction::Take {
                    amount: 64,
                    source: ItemStackSlotInfo {
                        container: 60,
                        dynamic_id: None,
                        slot: 50,
                        stack_net_id: -1_610_612_735,
                    },
                    destination: ItemStackSlotInfo {
                        container: 28,
                        dynamic_id: None,
                        slot: 0,
                        stack_net_id: 0,
                    },
                },
            ],
        }],
    });
    let encoded_req = req.encode(4096).unwrap();
    let (_, decoded_req) = BedrockPacket::decode(&encoded_req).unwrap();
    assert_eq!(decoded_req, req);
}
