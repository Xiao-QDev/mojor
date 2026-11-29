use std::net::SocketAddr;

use tracing::warn;

use crate::entity::{PlayerData, RegionPlayer, assign_uuid};
use crate::level::actor::RegionEvent;
use crate::level::region::RegionId;
use crate::network::protocol::entity_event::{
    ENTITY_EVENT_HURT, EntityEventPacket, SetHealthPacket,
};
use crate::network::protocol::item::ItemStack;
use crate::network::protocol::level_event::LevelEventPacket;
use crate::network::protocol::login::LoginPacket;
use crate::network::protocol::update_block::UpdateBlockPacket;

use super::broadcast::reply;
use super::login::{client_protocol, login_sequence, protocol_accepted};
use super::{GAMEMODE_CREATIVE, NetworkState, SendCmd};

impl NetworkState {
    pub(crate) fn on_login(&mut self, addr: SocketAddr, packet: &[u8], out: &mut Vec<SendCmd>) {
        if self.players.get(&addr).is_some_and(|state| state.logged_in) {
            return;
        }

        let login = match LoginPacket::decode(&packet[1..]) {
            Ok(login) => login,
            Err(_) => {
                return;
            }
        };

        let eid = self.next_eid;
        self.next_eid += 1;

        let accepted = protocol_accepted(&login);
        let (spawn_block, spawn_position) = self.spawn_point();
        let bodies = login_sequence(
            &login,
            self.gamemode,
            self.difficulty,
            self.seed,
            spawn_block,
            spawn_position,
            &self.world_time,
        );
        let view_distance = self.view_distance();

        // 玩家身份由服务端分配 存档按 uuid 落到 playerdata/<uuid>.dat 与 Java 版一致
        // 同名的另一台设备带来的是另一个 uuid 只能拿到自己那份 读不到别人的背包
        let uuid = assign_uuid(login.client_uuid, &login.username);
        // 有档就恢复位置朝向背包 没有就停在出生点
        let saved = self
            .level
            .data_dir()
            .and_then(|dir| PlayerData::load(dir, uuid, &login.username));

        let state = self.players.entry(addr).or_default();
        state.logged_in = true;
        state.eid = eid;
        state.uuid = uuid;
        let protocol = client_protocol(&login);
        state.username = login.username;
        state.skin = login.skin;
        state.protocol = protocol;
        state.gamemode = self.gamemode;
        state.difficulty = self.difficulty;
        state.position = spawn_position;
        if let Some(data) = saved {
            data.apply_to(state);
        }
        // 区块队列由 region 线程自己推进 这里只把视图交过去
        state.spawn_pending = accepted;
        let snapshot = state.clone();
        // 登录完成 放开这条连接的下行 旧会话在途的残包在此之前已被丢弃
        out.push(SendCmd::SessionReady { addr });
        out.push(reply(addr, bodies));

        if accepted {
            // 归属表与视野兴趣都由 Level/属主分片维护，登录只需把玩家交给分片
            self.level
                .join(addr, RegionPlayer::new(snapshot, view_distance));
            // 进入即存一次 登录时就写出 playerdata/<uuid>.dat
            // 与下线存档 停机兜底(save_all_players) 三者独立互不依赖
            if let Some(dir) = self.level.data_dir() {
                let data = PlayerData::from_state(state);
                if let Err(e) = data.save(dir, state.uuid) {
                    warn!("保存玩家数据失败 {}: {e}", state.username);
                }
            }
        }
    }

    // region 做完了世界改动 结果在这里落地
    // global region 只管玩家目录 背包与下行 实体本身归分片
    pub(crate) fn on_region_event(&mut self, event: RegionEvent, out: &mut Vec<SendCmd>) {
        match event {
            RegionEvent::BlockBroken {
                addr,
                x,
                y,
                z,
                id,
                meta,
                ok,
                paired,
            } => {
                if !ok {
                    // 没让挖(基岩) 客户端可能已经把这格本地删了 只发给他本人补回去
                    // 空气没什么可补 避免白白打一条包
                    if id != 0 {
                        let packet = UpdateBlockPacket::single(x, y, z, id, meta).encode();
                        out.push(reply(addr, vec![packet]));
                    }
                    return;
                }
                let block_id = id;
                // 门连带另一半 两格都要让所有人看到变空气与碎屑
                let mut cells = vec![(x, y, z, id, meta)];
                if let Some(other) = paired {
                    cells.push(other);
                }
                for &(bx, by, bz, _, _) in &cells {
                    out.extend(self.broadcast_block(bx, by, bz, 0, 0));
                }
                for &(bx, by, bz, bid, bmeta) in &cells {
                    out.extend(self.broadcast_destroy(bx, by, bz, bid, bmeta));
                }
                // 容器内容与关窗由方块属主分片在挖掉时处理
                // 掉落物交给方块属主分片生成 创造模式没有掉落
                // 按 Nukkit Block::getDrops 换算 有些方块状态位不能带进物品 damage
                if self.gamemode & GAMEMODE_CREATIVE == 0 {
                    for drop in crate::item::drops::drops_for(block_id, meta, x, y, z) {
                        let eid = self.next_eid;
                        self.next_eid += 1;
                        self.level.add_drop(x, z, eid, drop, (x, y, z));
                    }
                }
            }
            RegionEvent::Pickup { addr, item } => {
                // 分片已经把掉落物移除了 这里把物品加进背包并刷新
                let updated = if let Some(state) = self.players.get_mut(&addr) {
                    state.add_item(item);
                    out.push(reply(addr, vec![state.inventory_packet().encode()]));
                    Some(state.clone())
                } else {
                    None
                };
                if let Some(state) = updated {
                    self.sync_player(addr, state);
                }
            }
            RegionEvent::DropsSnapshot { region, drops } => {
                self.drops_by_region.insert(region, drops);
                self.drops = self.drops_by_region.values().flatten().cloned().collect();
            }
            RegionEvent::PlayerRegion { addr, state, .. } => {
                // 归属已由接管分片就地写进共享表 这里只同步位置镜像
                if let Some(slot) = self.players.get_mut(&addr) {
                    *slot = *state;
                }
            }
            RegionEvent::PlayersSync { players } => {
                // 异步包处理后的状态回写：只更新仍然在线的玩家，
                // 避免下线后迟到的回写把镜像重新插回来
                for (peer, state) in players {
                    if let Some(slot) = self.players.get_mut(&peer) {
                        *slot = state;
                    }
                }
            }
            RegionEvent::Health { health } => {
                // 只存快照 分片退出后由 RegionIdle 顺手清掉
                self.region_health
                    .insert(RegionId { x: health.region.0, z: health.region.1 }, health);
            }
            RegionEvent::RegionIdle { region } => {
                // 还有玩家归属这里就不撤；别的玩家的视野跨到这片区域也不能撤，
                // 否则跨界区块的属主分片会在生成较慢时先被回收，下发只能反复退队列。
                let referenced = self.level.region_has_player(region)
                    || self.players.values().any(|state| {
                        let cx = (state.position.0.floor() as i32) >> 4;
                        let cz = (state.position.2.floor() as i32) >> 4;
                        let ((min_x, min_z), (max_x, max_z)) = region.chunk_bounds();
                        let reach = self.view_distance;
                        min_x <= cx + reach
                            && max_x >= cx - reach
                            && min_z <= cz + reach
                            && max_z >= cz - reach
                    });
                if !referenced && self.level.remove_region(region) {
                    // 分片没了 它的掉落物与健康快照也要一起清掉
                    self.region_health.remove(&region);
                    self.drops_by_region.remove(&region);
                    self.drops = self.drops_by_region.values().flatten().cloned().collect();
                }
            }
            RegionEvent::EnsureRegion { region } => {
                // 跨界区块点名要这个属主 空闲回收过的分片在这里重建
                self.level.ensure_region(region);
            }
            RegionEvent::DoorToggled {
                addr: _,
                x,
                y,
                z,
                id,
                meta,
            } => {
                // 门真的翻了才到这 把新 meta 和开关音效一起推给视野内的人
                out.extend(self.broadcast_block(x, y, z, id, meta));
                let sound = LevelEventPacket::sound_door(x, y, z).encode();
                out.extend(self.broadcast_level_event(x, y, z, sound));
            }
            RegionEvent::BlockPlaced {
                addr,
                origin,
                cells,
                item,
                ok,
            } => {
                if !ok {
                    // 目标格被占 没放下去 把扣掉的物品原样退回来
                    let updated = if self.gamemode & GAMEMODE_CREATIVE == 0 {
                        self.players.get_mut(&addr).and_then(|state| {
                            state.add_item(ItemStack::new(item, 1));
                            out.push(reply(addr, vec![state.inventory_packet().encode()]));
                            Some(state.clone())
                        })
                    } else {
                        None
                    };
                    if let Some(state) = updated {
                        self.sync_player(addr, state);
                    }
                    return;
                }
                // 门/床 一次两格 每格都要广播 客户端才会把另一半也画出来
                let mut written = vec![cells.first];
                if let Some(second) = cells.second {
                    written.push(second);
                }
                for cell in written {
                    out.extend(self.broadcast_block(
                        origin.0 + cell.dx,
                        origin.1 + cell.dy,
                        origin.2 + cell.dz,
                        cell.id,
                        cell.meta,
                    ));
                }
            }
            // 液体流动/重力方块下落等服务端自发改动 只广播给所有人 不碰背包/掉落
            RegionEvent::BlockChanged { cells } => {
                for cell in cells {
                    out.extend(self.broadcast_block(cell.x, cell.y, cell.z, cell.id, cell.meta));
                }
            }
            RegionEvent::FallRequested { x, y, z, id, meta } => {
                // 重力方块失去支撑 global 这里分配 eid 再回投给属主分片生成实体
                let eid = self.next_eid;
                self.next_eid += 1;
                let creative = self.gamemode & GAMEMODE_CREATIVE != 0;
                self.level.add_falling_block(x, y, z, eid, id, meta, creative);
            }
            RegionEvent::FallingBlockDropped { x, y, z, id, meta, creative } => {
                // 原版 FallingBlock 落地失败时 spawnAtLocation: 变回掉落物
                // 创造模式不出掉落 与挖掘掉落逻辑一致
                if !creative {
                    for drop in crate::item::drops::drops_for(id, meta, x, y, z) {
                        let eid = self.next_eid;
                        self.next_eid += 1;
                        self.level.add_drop(x, z, eid, drop, (x, y, z));
                    }
                }
            }
            RegionEvent::LaunchProjectile { kind, position, direction, speed } => {
                // 投掷物实体由抛出点分片生成 global 这里分配全局唯一 eid
                let eid = self.next_eid;
                self.next_eid += 1;
                self.level.launch_projectile(eid, kind, position, direction, speed);
            }
            RegionEvent::DamagePlayer { addr, damage } => {
                // 下落方块砸中 扣血并下发 SetHealth 受击动画给附近所有玩家
                let victim = self.players.get_mut(&addr).map(|state| {
                    state.health = (state.health - damage).max(0);
                    (state.health, state.eid, state.position)
                });
                if let Some((health, eid, position)) = victim {
                    out.push(reply(addr, vec![SetHealthPacket { health }.encode()]));
                    let hurt = EntityEventPacket { eid, event: ENTITY_EVENT_HURT }.encode();
                    out.extend(self.broadcast_at(
                        position.0.floor() as i32,
                        position.1.floor() as i32,
                        position.2.floor() as i32,
                        vec![hurt],
                        None,
                    ));
                }
            }
        }
    }

    // global region 改过玩家状态后回写分片 保持权威与镜像一致
    fn sync_player(&mut self, addr: SocketAddr, state: crate::entity::PlayerState) {
        let Some(id) = self.level.player_region(addr) else {
            return;
        };
        self.level.sync_player(addr, id, state);
    }

}
