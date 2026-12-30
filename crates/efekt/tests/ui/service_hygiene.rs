//! Expands both macros without a prelude, next to items whose names the generated code could use.

#![no_implicit_prelude]
#![deny(warnings)]
#![allow(dead_code)]

mod declarations {
    pub struct Send;
    pub struct Sync;
    pub struct Sized;
    pub struct Future;
    pub struct Provides;
    pub struct Provided;
    pub mod core {}

    #[::efekt::service]
    pub trait Service {
        fn service(&self) -> u8;
    }

    #[::efekt::service(send)]
    pub trait Env {
        async fn env(&self) -> u8 {
            2
        }
    }

    #[::efekt::service]
    pub trait T {
        async fn t(&self) -> u8;
    }
}

mod application {
    use super::declarations::{Env as Renamed, T};

    pub struct Fixed;

    impl super::declarations::Service for Fixed {
        fn service(&self) -> u8 {
            1
        }
    }

    impl Renamed for Fixed {}

    impl T for Fixed {
        async fn t(&self) -> u8 {
            3
        }
    }

    #[derive(::efekt::Environment)]
    pub struct App<S, K, E> {
        #[provides(super::declarations::Service)]
        pub service: S,
        #[provides(Renamed)]
        pub env: K,
        #[provides(T)]
        pub r#type: E,
    }
}

fn sum<R>(env: &R) -> u8
where
    R: declarations::HasService + declarations::HasEnv + declarations::HasT,
{
    use declarations::{Env, Service, T};

    let first = env.service().service();
    let second = ::pollster::block_on(env.env().env());
    first + second + ::pollster::block_on(env.t().t())
}

fn main() {
    let app = application::App {
        service: application::Fixed,
        env: application::Fixed,
        r#type: application::Fixed,
    };
    ::std::assert_eq!(sum(&app), 6);
    ::std::assert_eq!(sum(&&app), 6);
}
