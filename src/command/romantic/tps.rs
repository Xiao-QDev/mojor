use crate::tick::metrics::{RegionHealth, TARGET_TPS, TickStats};

const REGION_BLOCKS: i32 = 512;

#[derive(Eq, PartialEq, Debug)]
pub enum CommandTps {
    Tps,
}

impl CommandTps {
    pub fn execute(
        &self,
        stats: Option<TickStats>,
        regions: &[RegionHealth],
        online: usize,
        world: &str,
    ) -> Vec<String> {
        let mut lines = vec![
            "§bServer Health Report".to_string(),
            format!("§7- §fOnline Players: §a{online}"),
            format!("§7- §fTotal regions: §a{}", regions.len()),
        ];

        match stats {
            Some(stats) => {
                let color = if stats.tps >= TARGET_TPS - 0.5 { "§a" } else { "§c" };
                lines.push(format!(
                    "§7- §fMain {color}{:.2} TPS§f at §a{:.2}/{:.2} ms§f, lag §a{:.0} ms",
                    stats.tps, stats.mspt_avg, stats.mspt_max, stats.lag_ms
                ));
            }
            None => lines.push("§7- §fMain TPS: §a20.00 §7(no sample yet)".to_string()),
        }

        if regions.is_empty() {
            lines.push("§7- §fNo region data yet".to_string());
            return lines;
        }

        let mut by_util = regions.to_vec();
        by_util.sort_by(|a, b| b.utilisation().total_cmp(&a.utilisation()));
        let mut tps: Vec<f32> = regions.iter().map(|r| r.tps).collect();
        tps.sort_by(f32::total_cmp);

        lines.push(format!(
            "§7- §fUtilisation: §a{:.1}%§7 / 100.0%",
            by_util[0].utilisation()
        ));
        lines.push(format!("§7- §fLowest Region TPS: §a{:.2}", tps[0]));
        lines.push(format!("§7- §fMedian Region TPS: §a{:.2}", tps[tps.len() / 2]));
        lines.push(format!("§7- §fHighest Region TPS: §a{:.2}", tps[tps.len() - 1]));
        lines.push("§bHighest 3 utilisation regions".to_string());

        for region in by_util.iter().take(3) {
            let cx = region.region.0 * REGION_BLOCKS + REGION_BLOCKS / 2;
            let cz = region.region.1 * REGION_BLOCKS + REGION_BLOCKS / 2;
            lines.push(format!("§7- §fRegion around block (w:'§b{world}§f',{cx},64,{cz})"));
            lines.push(format!(
                "  §a{:.1}%§f util at §a{:.2} MSPT§f at §a{:.2} TPS",
                region.utilisation(),
                region.mspt,
                region.tps
            ));
            lines.push(format!(
                "  §fChunks: §a{}§f Players: §a{}§f Entities: §a{}§f Peak: §a{:.2} ms",
                region.chunks, region.players, region.entities, region.max_mspt
            ));
        }
        lines
    }
}
