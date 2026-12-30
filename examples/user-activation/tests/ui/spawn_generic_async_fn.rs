use user_activation::{Database, HasDatabase, load_user};

fn spawn<F>(future: F)
where
    F: Future<Output: Send> + Send + 'static,
{
    tokio::spawn(future);
}

fn spawn_load<R>(env: R)
where
    R: HasDatabase<Database: Database + Sync> + Send + Sync + 'static,
{
    spawn(load_user(42).run_with(env));
}

fn main() {}
