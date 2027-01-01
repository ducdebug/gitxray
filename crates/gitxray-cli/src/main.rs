use std::cmp::Reverse;
use std::path::Path;
use std::time::Instant;

use anyhow::Context;
use gitxray_core::{Node, NodeKind};

fn main() -> anyhow::Result<()> {
    let repo_path = std::env::args()
        .nth(1)
        .context("Thiếu đường dẫn repo. Cách dùng: gitxray-cli <repo-path>")?;

    let start = Instant::now();
    let snapshot = gitxray_core::open_repo(Path::new(&repo_path))?;
    let elapsed = start.elapsed();

    let total_mb = snapshot.total_size as f64 / (1024.0 * 1024.0);
    println!("Repo: {repo_path}");
    println!("Thời gian đọc: {:.2} ms", elapsed.as_secs_f64() * 1000.0);
    println!("Tổng số file: {}", snapshot.file_count);
    println!(
        "Tổng dung lượng: {} bytes ({:.2} MB)",
        snapshot.total_size, total_mb
    );

    let mut files: Vec<&Node> = snapshot
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::File)
        .collect();

    files.sort_by_key(|node| Reverse(node.size));

    println!("\nTop 10 file nặng nhất:");
    for (idx, file) in files.iter().take(10).enumerate() {
        println!(
            "{:>2}. {:>10} bytes  {}",
            idx + 1,
            file.size,
            snapshot.path(file.path_id)
        );
    }

    Ok(())
}
