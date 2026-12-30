use overtrue_like::{Error, LikeStore, Target};
use std::sync::Arc;
use tokio::sync::Barrier;

#[tokio::test]
async fn likes_are_idempotent_and_persist_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("likes.sqlite");
    let store = LikeStore::open(&path).await.unwrap();
    let post = Target::new("post", 1);
    let first = store.like("alice", &post).await.unwrap();
    assert!(first.created_at > 0);
    assert_eq!(first, store.like("alice", &post).await.unwrap());
    store.like("bob", &post).await.unwrap();
    drop(store);

    let store = LikeStore::open(&path).await.unwrap();
    assert_eq!(store.total_likers(&post).await.unwrap(), 2);
    assert_eq!(store.likers(&post, 2, 0).await.unwrap(), ["bob", "alice"]);
    assert_eq!(store.likers(&post, 1, 1).await.unwrap(), ["alice"]);
    assert_eq!(store.likes("alice", None, 5, 0).await.unwrap(), [first]);
    store.unlike("alice", &post).await.unwrap();
    store.unlike("alice", &post).await.unwrap();
    assert!(!store.has_liked("alice", &post).await.unwrap());
    assert!(store.has_liked("bob", &post).await.unwrap());
    assert_eq!(store.total_likers(&post).await.unwrap(), 1);
}

#[tokio::test]
async fn likes_are_scoped_by_type_user_and_id() {
    let store = LikeStore::open(":memory:").await.unwrap();
    let post = Target::new("post", 1);
    let user = Target::user(1);
    let book = Target::new("book", 1);
    store.like("user-id", &user).await.unwrap();
    let liked = store.like("user-id", &post).await.unwrap();
    store.like("user-id", &book).await.unwrap();
    assert_eq!(store.total_likes("user-id").await.unwrap(), 3);
    assert_eq!(store.total_likes("other").await.unwrap(), 0);
    assert_eq!(store.likes("user-id", None, 1, 1).await.unwrap()[0], liked);
    assert_eq!(
        store.likes("user-id", Some("post"), 2, 0).await.unwrap(),
        [liked]
    );
    assert!(!store.toggle("user-id", &post).await.unwrap());
    assert_eq!(store.total_likes("user-id").await.unwrap(), 2);
    assert!(store.toggle("user-id", &post).await.unwrap());
    assert!(store.has_liked("user-id", &post).await.unwrap());
    assert!(matches!(
        store.like("", &book).await,
        Err(Error::InvalidIdentity)
    ));
    assert!(matches!(
        store.toggle("abc", &Target::new(" ", 1)).await,
        Err(Error::InvalidIdentity)
    ));
}

#[tokio::test]
async fn batch_status_preserves_order_duplicates_and_special_characters() {
    let store = LikeStore::open(":memory:").await.unwrap();
    let post = Target::new("post", "8b481911-bde9-4eee-8e0c-e068e8623c88");
    let book = Target::new("book", &post.id);
    let custom = Target::new("书:名", "x:'\" ?[]");
    store.like("alice", &post).await.unwrap();
    store.like("alice", &custom).await.unwrap();
    store.like("bob", &book).await.unwrap();
    let page = [book, post.clone(), custom, post];
    let result = store.attach_like_status("alice", &page).await.unwrap();
    assert!(result.iter().map(|r| &r.target).eq(page.iter()));
    assert!(
        result
            .iter()
            .map(|r| r.has_liked)
            .eq([false, true, true, true])
    );
    assert!(
        store
            .attach_like_status("alice", &[])
            .await
            .unwrap()
            .is_empty()
    );
    let large = vec![page[1].clone(); 1200];
    let result = store.attach_like_status("alice", &large).await.unwrap();
    assert_eq!(result.len(), 1200);
    assert!(result.iter().all(|r| r.has_liked));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn separate_connections_enforce_uniqueness_and_toggle_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.sqlite");
    let post = Target::new("post", 1);
    let store = LikeStore::open(&path).await.unwrap();
    let barrier = Arc::new(Barrier::new(8));
    let mut tasks = vec![];
    for _ in 0..8 {
        let store = LikeStore::open(&path).await.unwrap();
        let (barrier, post) = (barrier.clone(), post.clone());
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            store.like("a", &post).await.unwrap()
        }));
    }
    let original = tasks.pop().unwrap().await.unwrap();
    for task in tasks {
        assert_eq!(original, task.await.unwrap());
    }
    assert_eq!(store.total_likers(&post).await.unwrap(), 1);

    let mut toggles = vec![];
    for _ in 0..8 {
        let store = LikeStore::open(&path).await.unwrap();
        let (barrier, post) = (barrier.clone(), post.clone());
        toggles.push(tokio::spawn(async move {
            barrier.wait().await;
            store.toggle("a", &post).await.unwrap()
        }));
    }
    let mut on = 0;
    for task in toggles {
        if task.await.unwrap() {
            on += 1;
        }
    }
    assert_eq!(on, 4);
    assert_eq!(store.total_likers(&post).await.unwrap(), 1);
}
