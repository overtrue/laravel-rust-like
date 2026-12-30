# Laravel Rust Like

[overtrue/laravel-like](https://github.com/overtrue/laravel-like) 的 Rust 移植。支持给文章、书籍、用户等对象点赞，按类型分页查询用户喜欢的内容，并给混合列表批量附加点赞状态。

| 包 | 用途 |
| --- | --- |
| [overtrue-like](https://crates.io/crates/overtrue-like) | 基于 Tokio 和 SQLite 的独立 Rust 库 |
| [overtrue-laravel-like](https://crates.io/crates/overtrue-laravel-like) | Laravel for Rust 0.7.0 的配置、服务注册和依赖注入，重导出核心库 |

## 安装

使用 Rust 1.99 或更高版本。从 crates.io 安装时，按项目选择一组依赖。

```toml
# 独立 Rust 应用
[dependencies]
overtrue-like = "0.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```toml
# Laravel for Rust 项目
[dependencies]
laravel-rust = "=0.7.0"
overtrue-laravel-like = "0.1"
```

从 Git 安装时，将上方对应的点赞包依赖替换为以下一行。

```toml
overtrue-like = { git = "https://github.com/overtrue/laravel-rust-like" }
# 或用于 Laravel for Rust
overtrue-laravel-like = { git = "https://github.com/overtrue/laravel-rust-like" }
```

## 独立使用

```rust
use overtrue_like::{Error, LikeStore, Target};

#[tokio::main]
async fn main() -> Result<(), Error> {
    let store = LikeStore::open("like.sqlite").await?;
    let post = Target::new("post", 42);
    let book = Target::new("book", 42);
    let liked = store.like("alice", &post).await?;
    assert_eq!(liked, store.like("alice", &post).await?);
    assert!(store.has_liked("alice", &post).await?);

    let page = [post.clone(), book];
    for item in store.attach_like_status("alice", &page).await? {
        println!("{:?} {}", item.target, item.has_liked);
    }
    let posts = store.likes("alice", Some("post"), 20, 0).await?;
    println!("{posts:?}");
    store.unlike("alice", &post).await?;
    Ok(())
}
```

用户 ID 使用字符串，目标由类型和 ID 共同标识。同 ID 的文章和书籍各自计数，也可以用 `Target::user(id)` 表示用户。应用负责校验用户身份、目标是否存在和操作权限。

- `like` 返回点赞记录，重复点赞保留原有 ID 和创建时间（Unix 秒）。`unlike` 在没有记录时也成功。`toggle` 原子切换并返回切换后的点赞状态。
- `has_liked` 查询单个目标。`attach_like_status` 通过一次 SQL 查询返回带有 `target` 和 `has_liked` 的新列表，保留输入顺序和重复项。可以按顺序将结果与业务对象配对。
- `total_likes(user)` 返回用户点过的赞数，`total_likers(target)` 返回目标的获赞数。
- `likes(user, kind, limit, offset)` 按创建顺序倒序返回点赞记录，`kind` 传 `None` 可查询全部类型。`likers(target, limit, offset)` 按同样顺序返回点赞用户 ID。

## Laravel for Rust

在应用的 `Application::configure()` 构建链中注册服务提供者。

```rust
use overtrue_laravel_like::OvertrueLikeServiceProvider;

// 在 .create() 之前添加
.with_providers(|providers| {
    providers.add(OvertrueLikeServiceProvider);
})
```

首次解析 `LikeStore` 时创建应用级单例，默认使用应用目录下的 `storage/like.sqlite`。可在 `.env` 中指定相对于 `storage/` 的文件名或绝对路径，父目录须已存在且可写。

```dotenv
LIKE_DATABASE=like.sqlite
```

路由可以直接注入服务。以下示例返回文章 42 的获赞数。

```rust
use laravel::container::Inject;
use overtrue_laravel_like::{LikeStore, Target};

async fn like_count(store: Inject<LikeStore>) -> laravel::Result<String> {
    let total = store.total_likers(&Target::new("post", 42)).await?;
    Ok(total.to_string())
}
```

## 存储和兼容范围

首次打开文件时自动创建 `overtrue_likes` 表及索引。每个实例共享一个 SQLite 连接，阻塞操作使用 Tokio 的阻塞线程池。跨连接写入使用 SQLite 事务和唯一约束，锁等待上限为 5 秒。适合共享同一持久文件的单机服务。

当前版本独立管理 SQLite 文件，未集成宿主 ORM、模型事件、自定义表名或 PHP 原表迁移。查询返回目标标识和点赞记录，业务模型由应用自行加载。

## 验证

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

集成测试覆盖文件重开、跨连接并发、重复点赞、批量查询、分页，以及 Laravel 应用中的配置解析与 HTTP 路由注入。

MIT
