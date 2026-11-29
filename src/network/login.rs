use bytes::Bytes;
use tracing::warn;

use crate::network::protocol::adventure_settings::{
    AdventureSettingsPacket, FLAG_ALLOW_FLIGHT, FLAG_AUTO_JUMP, PERMISSION_MEMBER,
};
use crate::item::inventory::CraftingManager;
use crate::network::protocol::container::CraftingDataPacket;
use crate::network::protocol::container_set_content::ContainerSetContentPacket;
use crate::network::protocol::login::LoginPacket;
use crate::network::protocol::move_player::EYE_HEIGHT;
use crate::network::protocol::pid::{ACCEPTED_PROTOCOLS, CURRENT_PROTOCOL};
use crate::network::protocol::play_status::{
    LOGIN_FAILED_CLIENT, LOGIN_FAILED_SERVER, LOGIN_SUCCESS, PLAYER_SPAWN, PlayStatusPacket,
};
use crate::network::protocol::respawn::RespawnPacket;
use crate::network::protocol::set_difficulty::SetDifficultyPacket;
use crate::network::protocol::set_player_gametype::SetPlayerGameTypePacket;
use crate::network::protocol::set_spawn_position::SetSpawnPositionPacket;
use crate::network::protocol::start_game::StartGamePacket;
use crate::network::protocol::update_attributes::UpdateAttributesPacket;

use super::GAMEMODE_CREATIVE;
use crate::level::WorldTime;

pub(crate) fn protocol_accepted(login: &LoginPacket) -> bool {
    // Genisys 对 protocol1 做白名单；protocol2 作为兜底字段也一起认。
    ACCEPTED_PROTOCOLS.contains(&login.protocol1) || ACCEPTED_PROTOCOLS.contains(&login.protocol2)
}

/// 本次会话实际协商的协议号：Genisys 用 protocol1 作为会话版本。
pub(crate) fn client_protocol(login: &LoginPacket) -> i32 {
    login.protocol1
}

pub(crate) fn login_sequence(
    login: &LoginPacket,
    gamemode: u8,
    difficulty: i32,
    seed: u32,
    spawn_block: (i32, i32, i32),
    spawn_position: (f32, f32, f32),
    world_time: &WorldTime,
) -> Vec<Bytes> {
    let mut packets = Vec::new();

    if !protocol_accepted(login) {
        warn!(
            protocol1 = login.protocol1,
            protocol2 = login.protocol2,
            "客户端协议版本不匹配"
        );
        // 低于当前协议 → 客户端过旧；高于/未知 → 服务端过旧（Genisys 同款分流）
        let status = if login.protocol1 < CURRENT_PROTOCOL {
            LOGIN_FAILED_CLIENT
        } else {
            LOGIN_FAILED_SERVER
        };
        packets.push(PlayStatusPacket { status }.encode());
        return packets;
    }

    packets.push(PlayStatusPacket { status: LOGIN_SUCCESS }.encode());
    packets.push(
        StartGamePacket {
            // 客户端不生成地形 种子只用于它自己的环境计算
            seed: seed as i32,
            dimension: 0,
            generator: 1,
            gamemode: (gamemode & 0x01) as i32,
            // 与 Nukkit 一致 客户端自视角的实体 id 固定为 0
            eid: 0,
            // spawn 是方块坐标不动 实体 position 的 y 客户端按眼睛位置解释
            spawn: spawn_block,
            position: (spawn_position.0, spawn_position.1 + EYE_HEIGHT, spawn_position.2),
            b1: true,
            b2: true,
            b3: false,
            unknown: String::new(),
        }
        .encode(),
    );
    // 照搬 Nukkit Level.sendTime(player) 停时先补 started=true 再发 started=false
    packets.extend(world_time.time_packets());
    packets.push(
        SetSpawnPositionPacket {
            x: spawn_block.0,
            y: spawn_block.1,
            z: spawn_block.2,
        }
        .encode(),
    );
    // eid 0 固定代表客户端自己的实体 含饥饿条属性
    packets.push(UpdateAttributesPacket::survival_full(0, crate::item::food::MAX_FOOD).encode());
    packets.push(
        SetDifficultyPacket {
            difficulty,
        }
        .encode(),
    );
    packets.push(
        SetPlayerGameTypePacket {
            gamemode: (gamemode & 0x01) as i32,
        }
        .encode(),
    );
    packets.push(adventure_settings(gamemode).encode());
    // 客户端靠这张表在合成网格里算产物 没下发就完全不能合成
    packets.push(
        CraftingDataPacket { clean_recipes: true }
            .encode(&CraftingManager::new()),
    );
    packets
}

// 生存不给飞行权限 创造才有
pub(crate) fn adventure_settings(gamemode: u8) -> AdventureSettingsPacket {
    let mut flags = FLAG_AUTO_JUMP;
    if gamemode & GAMEMODE_CREATIVE != 0 {
        flags |= FLAG_ALLOW_FLIGHT;
    }
    AdventureSettingsPacket {
        flags,
        user_permission: PERMISSION_MEMBER,
        global_permission: PERMISSION_MEMBER,
    }
}

pub(crate) fn spawn_sequence(position: (f32, f32, f32), gamemode: u8) -> Vec<Bytes> {
    let mut packets = vec![
        // 背包与盔甲槽 生存模式下客户端以此为准
        ContainerSetContentPacket::empty_inventory().encode(),
        ContainerSetContentPacket::empty_armor().encode(),
    ];
    // 创造模式额外下发创造背包(window 0x79) 客户端以此渲染创造物品栏
    // 照搬 Nukkit Player.sendCreativeInventory
    if gamemode & GAMEMODE_CREATIVE != 0 {
        packets.push(
            ContainerSetContentPacket::creative(crate::item::creative::creative_inventory())
                .encode(),
        );
    }
    packets.push(
        RespawnPacket {
            x: position.0,
            // 与 StartGame 一致 客户端把这里的 y 当眼睛位置
            y: position.1 + EYE_HEIGHT,
            z: position.2,
        }
        .encode(),
    );
    packets.push(
        PlayStatusPacket {
            status: PLAYER_SPAWN,
        }
        .encode(),
    );
    packets
}
