use std::time::Instant;

use bedrust_auth::BedrockCipher;
use bedrust_chunk::ChunkPos;
use bedrust_entity::{find_path, EntityKind, EntityWorld, GridPos, Vec3};
use bedrust_net::raknet::reliability::{Datagram, Frame, Reliability};
use bedrust_protocol::{BatchConfig, CompressionAlgorithm, PacketBatch};
use bedrust_world::{ChunkGenerator, FlatWorldGenerator};

fn main() {
    println!("=== bedrust-core Real Performance Benchmarks ===");

    // 1. RakNet Datagram Encode + Decode
    let iters = 50_000u64;
    let dgram = Datagram {
        flags: 0x84,
        sequence_number: 12345,
        frames: vec![Frame {
            reliability: Reliability::ReliableOrdered,
            reliable_index: Some(1),
            sequenced_index: None,
            ordered_index: Some(1),
            order_channel: Some(0),
            split: None,
            payload: vec![0xfe; 256],
        }],
    };
    let t0 = Instant::now();
    for _ in 0..iters {
        let raw = dgram.encode(1400).unwrap();
        let _ = Datagram::decode(&raw).unwrap();
    }
    let dt = t0.elapsed();
    println!(
        "[bench] raknet_datagram_roundtrip (256B): {} ops in {:.2?} ({:.0} ops/sec)",
        iters,
        dt,
        iters as f64 / dt.as_secs_f64()
    );

    // 2. Bedrock PacketBatch Zlib & Snappy Compression Roundtrip (1KB payload)
    let batch = PacketBatch {
        packets: vec![vec![0x42; 1024]],
    };
    let cfg = BatchConfig::default();
    let comp_iters = 5_000u64;
    for (name, algo) in [
        ("zlib", CompressionAlgorithm::Zlib),
        ("snappy", CompressionAlgorithm::Snappy),
    ] {
        let t0 = Instant::now();
        for _ in 0..comp_iters {
            let enc = batch.encode(Some(algo), cfg).unwrap();
            let _ = PacketBatch::decode(&enc, true, cfg).unwrap();
        }
        let dt = t0.elapsed();
        println!(
            "[bench] batch_{}_roundtrip (1KB): {} ops in {:.2?} ({:.0} ops/sec)",
            name,
            comp_iters,
            dt,
            comp_iters as f64 / dt.as_secs_f64()
        );
    }

    // 3. BedrockCipher AES-256-CTR Encrypt + Decrypt Throughput (4KB packets)
    let key = [0xABu8; 32];
    let mut enc_cipher = BedrockCipher::new(key);
    let mut dec_cipher = BedrockCipher::new(key);
    let cipher_iters = 10_000u64;
    let plain = vec![0x5Au8; 4096];
    let t0 = Instant::now();
    for _ in 0..cipher_iters {
        let ct = enc_cipher.encrypt_packet(&plain);
        let _ = dec_cipher.decrypt_packet(&ct).unwrap();
    }
    let dt = t0.elapsed();
    let mb_total = (cipher_iters as f64 * 4096.0) / (1024.0 * 1024.0);
    println!(
        "[bench] aes256_ctr_roundtrip (4KB): {:.1} MB in {:.2?} ({:.1} MB/sec)",
        mb_total,
        dt,
        mb_total / dt.as_secs_f64()
    );

    // 4. Flat Chunk Generation + Bedrock v8 Paletted Network Encoding
    let chunk_iters = 200u64;
    let gen = FlatWorldGenerator;
    let t0 = Instant::now();
    for i in 0..chunk_iters {
        let chunk = gen.generate(ChunkPos { x: i as i32, z: 0 });
        let _ = chunk.encode_network_payload();
    }
    let dt = t0.elapsed();
    println!(
        "[bench] flat_chunk_gen_and_v8_encode: {} chunks in {:.2?} ({:.0} chunks/sec)",
        chunk_iters,
        dt,
        chunk_iters as f64 / dt.as_secs_f64()
    );

    // 5. EntityWorld 20 TPS Physics & AI Tick (500 entities x 100 ticks)
    let mut ew = EntityWorld::new(1000, 5.0);
    for i in 0..500 {
        let _ = ew.spawn(
            EntityKind::Zombie,
            Vec3::new((i % 25) as f32, 8.0, (i / 25) as f32),
        );
    }
    let ticks = 100u64;
    let t0 = Instant::now();
    for _ in 0..ticks {
        let _ = ew.tick(Some(Vec3::new(0.0, 5.0, 0.0)));
    }
    let dt = t0.elapsed();
    println!(
        "[bench] entity_physics_ai_tick (500 entities): {} ticks in {:.2?} ({:.3} ms/tick vs 50ms budget)",
        ticks,
        dt,
        (dt.as_secs_f64() * 1000.0) / ticks as f64
    );

    // 6. Bounded A* Grid Pathfinding around obstacle wall
    let pf_iters = 2_000u64;
    let walkable = |p: GridPos| !(p.x == 5 && (0..=8).contains(&p.z));
    let t0 = Instant::now();
    for _ in 0..pf_iters {
        let p = find_path(
            GridPos { x: 0, z: 4 },
            GridPos { x: 10, z: 4 },
            walkable,
            512,
        );
        assert!(p.is_some());
    }
    let dt = t0.elapsed();
    println!(
        "[bench] astar_pathfinding (around wall): {} paths in {:.2?} ({:.0} paths/sec)",
        pf_iters,
        dt,
        pf_iters as f64 / dt.as_secs_f64()
    );

    // 7. Multi-core Parallel Chunk Generation + Bedrock v8 Encoding
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    let par_chunks = 800usize;
    let per_worker = par_chunks.div_ceil(workers);
    let t0 = Instant::now();
    std::thread::scope(|s| {
        for w in 0..workers {
            let start = w * per_worker;
            let end = (start + per_worker).min(par_chunks);
            s.spawn(move || {
                let g = FlatWorldGenerator;
                for i in start..end {
                    let chunk = g.generate(ChunkPos {
                        x: i as i32,
                        z: w as i32,
                    });
                    let _ = chunk.encode_network_payload();
                }
            });
        }
    });
    let dt = t0.elapsed();
    println!(
        "[bench] multicore_chunk_gen_and_v8_encode ({} threads): {} chunks in {:.2?} ({:.0} chunks/sec)",
        workers,
        par_chunks,
        dt,
        par_chunks as f64 / dt.as_secs_f64()
    );
}
