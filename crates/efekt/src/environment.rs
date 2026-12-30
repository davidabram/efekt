/// Links a service trait to the key that identifies it.
///
/// [`#[service]`](macro@crate::service) makes this a supertrait of the service, so that
/// [`#[derive(Environment)]`](macro@crate::Environment) can find the key through any path to the
/// service. Every type implements it for every key, so it asks nothing of the implementations of a
/// service.
pub trait Service<K> {
    /// The key.
    type ServiceKey;
}

impl<K, T: ?Sized> Service<K> for T {
    type ServiceKey = K;
}

/// An environment that provides the service identified by `K`.
///
/// Effects do not name this trait. They require the accessor trait of the service, such as
/// `HasDatabase`, which every environment that provides the service implements.
///
/// [`#[derive(Environment)]`](macro@crate::Environment) implements this trait for the fields of a
/// struct. Implement it by hand for an environment that finds the service elsewhere, such as in a
/// nested struct:
///
/// ```
/// use efekt::{Environment, Provides, service};
///
/// #[service]
/// trait Clock {
///     fn now(&self) -> u64;
/// }
///
/// struct FixedClock(u64);
///
/// impl Clock for FixedClock {
///     fn now(&self) -> u64 {
///         self.0
///     }
/// }
///
/// #[derive(Environment)]
/// struct Platform {
///     #[provides(Clock)]
///     clock: FixedClock,
/// }
///
/// struct App {
///     platform: Platform,
/// }
///
/// impl Provides<ClockKey> for App {
///     type Provided = FixedClock;
///
///     fn provided(env: &Self) -> &FixedClock {
///         env.platform.clock()
///     }
/// }
///
/// let app = App { platform: Platform { clock: FixedClock(7) } };
///
/// assert_eq!(app.clock().now(), 7);
/// ```
///
/// References to an environment provide the same services. With the `alloc` feature, `Arc` and `Rc`
/// do too.
pub trait Provides<K> {
    /// The implementation of the service.
    type Provided;

    /// Borrows the service from `env`.
    fn provided(env: &Self) -> &Self::Provided;
}

macro_rules! forward {
    ($($(#[$attribute:meta])* $pointer:ty),* $(,)?) => {
        $(
            $(#[$attribute])*
            impl<K, T: Provides<K> + ?Sized> Provides<K> for $pointer {
                type Provided = T::Provided;

                fn provided(env: &Self) -> &T::Provided {
                    T::provided(env)
                }
            }
        )*
    };
}

forward! {
    &T,
    &mut T,
    #[cfg(feature = "alloc")]
    alloc::rc::Rc<T>,
    #[cfg(feature = "alloc")]
    alloc::sync::Arc<T>,
}
