use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc as std_mpsc;
use std::time::Instant;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};
use tracing::info;

use crate::error::Result;
use crate::level::chunk_loader::ChunkLoader;
use crate::level::generator::Generator;
use crate::network::{NetworkState, SendCmd};
use crate::raknet::server::socket::NetEvent;

pub const TICK_MS: u64 = 50;
// 每 10 秒把改过的区块写进 page cache
pub const SAVE_INTERVAL_TICKS: u64 = 200;
// 后台线程的刷盘间隔 比存档周期略长 保证每批写入之后都会被刷到
// 崩溃最多丢这一个周期的改动
pub const SYNC_INTERVAL: Duration = Duration::from_secs(12);

pub async fn run(
    mut net_rx: mpsc::Receiver<NetEvent>,
    cmd_tx: mpsc::Sender<SendCmd>,
    online_count: Arc<AtomicUsize>,
    gamemode: u8,
    storage: ChunkLoader,
    generator: Generator,
    seed: u32,
    view_distance: i32,
    io_workers: usize,
    world_name: String,
    max_players: u32,
) -> Result<()> {
    let mut ticker = interval(Duration::from_millis(TICK_MS));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

    // 停机信号只创建一次 避免每轮重建 future 丢失信号
    let shutdown = tokio::signal::ctrl_c();
    let mut shutdown = pin!(shutdown);

    let mut tick_count: u64 = 0;
    // 每拍开始的时间戳 gap 与 MSPT 都从这里算 统计口径见 tick::metrics
    let mut last_tick = Instant::now();
    // tick 边界之外处理网络事件的耗时 计入下一拍的 MSPT
    let mut off_tick_work = Duration::ZERO;
    let mut pending: Vec<NetEvent> = Vec::with_capacity(64);
    let mut network = NetworkState::with_loader(
        gamemode,
        storage,
        generator,
        seed,
        view_distance,
        io_workers,
        world_name,
    );
    network.set_max_players(max_players);
    // OP 名单与 server.toml 同级 用相对路径 控制台无条件 OP 可作引导
    network.load_ops("op.txt");
    // region 产出的下行直接走这条写通道 不再等主循环逐条展开
    network.set_network_sink(cmd_tx.clone());

    // 控制台命令 照搬 Nukkit CommandReader: 独立线程读 stdin 不阻塞 tokio
    // TTY 下支持 Tab 自动补全与行编辑(见 crate::console)
    let (console_tx, mut console_rx) = mpsc::channel::<String>(16);
    std::thread::Builder::new()
        .name("console".into())
        .spawn(move || crate::console::run(console_tx))
        .ok();

    // 刷盘放到后台 主循环只把改动写进 page cache 不会被磁盘阻塞
    let (sync_stop_tx, sync_stop_rx) = std_mpsc::channel::<()>();
    let sync_thread = network.sync_handle().and_then(|loader| {
        std::thread::Builder::new()
            .name("world-sync".into())
            .spawn(move || {
                loop {
                    match sync_stop_rx.recv_timeout(SYNC_INTERVAL) {
                        Ok(()) | Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(std_mpsc::RecvTimeoutError::Timeout) => {
                            let _ = loader.sync();
                        }
                    }
                }
            })
            .ok()
    });

    'main: loop {
        tokio::select! {
            _ = ticker.tick() => {
                // 实际间隔比标称多出来的部分是上一拍拖的时间
                let gap = last_tick.elapsed();
                last_tick = Instant::now();
                tick_count += 1;

                // 网络事件只在 tick 边界批量取出 保证状态变更顺序确定
                pending.clear();
                while let Ok(evt) = net_rx.try_recv() {
                    pending.push(evt);
                }

                for evt in &pending {
                    handle_net_event(&mut network, &cmd_tx, evt);
                }

                // 网络状态机的周期工作 目前是分批下发区块
                for cmd in network.tick().await {
                    let _ = cmd_tx.try_send(cmd);
                }

                if tick_count.is_multiple_of(SAVE_INTERVAL_TICKS) {
                    // 异步投递 不阻塞主循环 region 自己分批编码写盘
                    network.flush_world_async();
                }

                // 系统性能采样在 tick::os 的独立线程里跑 主循环不参与

                // 本拍耗时就是 MSPT 到这里本拍的活干完了 后面等的是下一拍的空闲
                network.record_tick(gap, last_tick.elapsed() + off_tick_work);
                off_tick_work = Duration::ZERO;
            }
            // 网络事件到达即处理，不再等 tick 边界批量取出
            maybe = net_rx.recv() => {
                match maybe {
                    Some(evt) => {
                        let started = Instant::now();
                        handle_net_event(&mut network, &cmd_tx, &evt);
                        off_tick_work += started.elapsed();
                    }
                    // RakNet 事件通道关闭说明服务端 socket 已退出
                    None => break 'main,
                }
            }
            Some(line) = console_rx.recv() => {
                let output = network.run_command(&line);
                for message in &output.messages {
                    info!("{message}");
                }
                for cmd in output.sync {
                    let _ = cmd_tx.try_send(cmd);
                }
            }
            _ = &mut shutdown => {
                if !network.is_shutdown_requested() {
                    const A: &[&str] = &[
                        "Stop! Hah... please try not to use Ctrl+C to stop the server next time, okay?",
                        "Could you please not use Ctrl+C? ...It's a bad habit.",
                        "I really don't get what you're thinking. Just don't press it next time, okay?",
                        "Hah... suit yourself.",
                        "oh my god...",
                        "Ctrl+C is a graceful shutdown, but I still wouldn't recommend it.",
                        "NO!NO!NO!"
                    ];
                    let n = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .subsec_nanos() as usize
                        % A.len();
                    info!("{}", A[n]);
                }
                break 'main;
            }
        }

        // MOTD 人数在这里统一刷新 UDP 只读计数 不把 RakNet 会话数当在线玩家
        online_count.store(network.online_count(), Ordering::Relaxed);

        // stop 命令从控制台或玩家触发 据此优雅停机
        if network.is_shutdown_requested() {
            break 'main;
        }
    }

    // 停机前把在线玩家和剩下的区块改动都写进存档
    // Ctrl+C 关服不会走 SessionClosed 必须在这里兜底存玩家
    network.save_all_players();
    let _ = network.flush_world();
    let _ = sync_stop_tx.send(());
    if let Some(handle) = sync_thread {
        let _ = handle.join();
    }
    let _ = network.sync_world();

    Ok(())
}

// 单个网络事件的落地。到达即调用，不再等 tick 边界批量处理。
fn handle_net_event(network: &mut NetworkState, cmd_tx: &mpsc::Sender<SendCmd>, evt: &NetEvent) {
    match evt {
        NetEvent::SessionOpened { id, addr, .. } => {
            network.on_session_opened(*id, addr);
        }
        NetEvent::SessionClosed { id, addr, reason } => {
            // 旧会话退役时新连接可能已经接管该端点 按 id 判断归属
            for cmd in network.on_session_closed(*id, addr, reason) {
                let _ = cmd_tx.try_send(cmd);
            }
        }
        NetEvent::GamePacket { id, addr, payload } => {
            // 旧会话的残留包丢弃 不能打进新会话
            if !network.session_matches(*id, addr) {
                return;
            }
            for cmd in network.handle_game_packet(*addr, payload) {
                match cmd {
                    // 玩家聊天的服务端镜像 直接打到控制台 不发给 RakNet
                    SendCmd::Console(line) => info!("{line}"),
                    other => {
                        let _ = cmd_tx.try_send(other);
                    }
                }
            }
        }
    }
}


