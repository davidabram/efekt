use efekt::service;

#[service]
struct Database;

#[service]
fn database() {}

#[service(unknown)]
trait UnknownOption {}

#[service(send, send)]
trait RepeatedOption {}

#[service(accessor)]
trait MissingAccessor {}

#[service(accessor = db)]
trait UnquotedAccessor {}

#[service(accessor = "my db")]
trait InvalidAccessor {}

#[service(accessor = "fn")]
trait KeywordAccessor {}

#[service]
trait Type {}

#[service]
trait Repository<T> {
    fn find(&self) -> T;
}

#[service(unknown)]
trait Borrowed<'a, const N: usize> {}

fn main() {}
