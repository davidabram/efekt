//! Derives environments for every supported form of a struct.

#![deny(warnings)]

use std::fmt::Debug;

use efekt::{Environment, service};

#[service]
trait Clock {
    fn now(&self) -> u64;
}

#[service]
trait Label {
    fn label(&self) -> &str;
}

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> u64 {
        7
    }
}

struct Named<'a>(&'a str);

impl Label for Named<'_> {
    fn label(&self) -> &str {
        self.0
    }
}

struct Table<const N: usize>([u64; N]);

impl<const N: usize> Clock for Table<N> {
    fn now(&self) -> u64 {
        self.0.iter().sum()
    }
}

#[derive(Environment)]
struct Concrete {
    #[provides(Clock)]
    clock: Fixed,
}

#[derive(Environment)]
struct Borrowing<'a, C: 'a, const N: usize = 2>
where
    C: Debug,
{
    #[provides(self::Label)]
    label: Named<'a>,
    #[provides(crate::Clock)]
    table: Table<N>,
    context: &'a C,
    pub retries: u32,
}

mod inner {
    #[derive(efekt::Environment)]
    pub(super) struct Nested<C, L> {
        #[provides(super::Clock)]
        clock: C,
        #[provides(super::Label)]
        label: L,
    }

    impl<C, L> Nested<C, L> {
        pub(super) fn new(clock: C, label: L) -> Self {
            Self { clock, label }
        }
    }
}

fn read<R: HasClock + HasLabel>(env: R) -> (u64, String) {
    (env.clock().now(), env.label().label().to_owned())
}

fn main() {
    assert_eq!(Concrete { clock: Fixed }.clock().now(), 7);

    let text = "efekt".to_owned();
    let borrowing = Borrowing {
        label: Named(&text),
        table: Table([1, 2, 3]),
        context: &text,
        retries: 3,
    };
    assert_eq!(read(&borrowing), (6, text.clone()));
    assert_eq!((borrowing.context.len(), borrowing.retries), (5, 3));

    assert_eq!(
        read(inner::Nested::new(Fixed, Named("nested"))),
        (7, "nested".to_owned())
    );

    #[derive(Environment)]
    struct Local<C> {
        #[provides(Clock)]
        clock: C,
        label: (),
    }
    let partial = Local {
        clock: Fixed,
        label: (),
    };
    assert_eq!(partial.clock().now(), 7);
    let () = partial.label;
}
