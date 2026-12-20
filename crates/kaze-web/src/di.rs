//! Type-keyed dependency injection container.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

struct Entry {
    type_name: &'static str,
    value: Arc<dyn Any + Send + Sync>,
}

impl Clone for Entry {
    fn clone(&self) -> Self {
        Self {
            type_name: self.type_name,
            value: Arc::clone(&self.value),
        }
    }
}

/// Identifies a dependency (`Arc<T>`) that a handler needs from the container.
#[derive(Clone, Copy, Debug)]
pub struct Dependency {
    pub(crate) type_id: TypeId,
    /// The type name, used in startup error messages.
    pub type_name: &'static str,
}

impl Dependency {
    /// The dependency on `Arc<T>`.
    pub fn of<T: ?Sized + 'static>() -> Self {
        Self {
            type_id: TypeId::of::<Arc<T>>(),
            type_name: std::any::type_name::<T>(),
        }
    }
}

/// Services keyed by type (`TypeId::of::<Arc<T>>()`).
///
/// The app owns one; each request also gets its own scope for values set with `Ctx::set`.
#[derive(Clone, Default)]
pub struct Container {
    services: HashMap<TypeId, Entry>,
}

impl Container {
    /// An empty container.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a concrete type.
    ///
    /// Panics if the type is already registered: registering the same type twice is
    /// almost always a configuration mistake. Use [`Container::override_arc`] if it is intended.
    pub fn register<T: Send + Sync + 'static>(&mut self, service: T) {
        self.register_arc(Arc::new(service));
    }

    /// Registers an `Arc<T>` (ideal for ports: `Arc<dyn MyRepository>`). Panics if already registered.
    pub fn register_arc<T: ?Sized + Send + Sync + 'static>(&mut self, service: Arc<T>) {
        let dep = Dependency::of::<T>();
        if self.services.contains_key(&dep.type_id) {
            panic!(
                "Kaze DI: `{}` is already registered; use override_arc to replace it",
                dep.type_name
            );
        }
        self.insert(dep, service);
    }

    /// Explicitly registers or replaces an `Arc<T>` (tests, per-environment config...).
    pub fn override_arc<T: ?Sized + Send + Sync + 'static>(&mut self, service: Arc<T>) {
        self.insert(Dependency::of::<T>(), service);
    }

    /// Inserts, overwriting. Used by the request scope, where replacing is expected.
    pub(crate) fn set<T: Send + Sync + 'static>(&mut self, value: T) {
        self.override_arc(Arc::new(value));
    }

    fn insert<T: ?Sized + Send + Sync + 'static>(&mut self, dep: Dependency, service: Arc<T>) {
        self.services.insert(
            dep.type_id,
            Entry {
                type_name: dep.type_name,
                value: Arc::new(service),
            },
        );
    }

    /// Resolves both concrete types and trait objects.
    pub fn resolve<T: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.services
            .get(&TypeId::of::<Arc<T>>())
            .and_then(|entry| entry.value.downcast_ref::<Arc<T>>())
            .cloned()
    }

    /// Whether `dep` is registered.
    pub fn contains(&self, dep: &Dependency) -> bool {
        self.services.contains_key(&dep.type_id)
    }

    /// Merges another container (e.g. a module's). Panics if both register the same type.
    pub fn merge(&mut self, other: Container) {
        for (type_id, entry) in other.services {
            if self.services.contains_key(&type_id) {
                panic!(
                    "Kaze DI: `{}` is registered by more than one module; register it once \
                     (e.g. on the root App) or use override_arc",
                    entry.type_name
                );
            }
            self.services.insert(type_id, entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    trait Port: Send + Sync {
        fn name(&self) -> &'static str;
    }
    struct A;
    impl Port for A {
        fn name(&self) -> &'static str {
            "A"
        }
    }
    struct B;
    impl Port for B {
        fn name(&self) -> &'static str {
            "B"
        }
    }

    #[test]
    fn resolves_concrete_types_and_trait_objects() {
        let mut c = Container::new();
        c.register(5_u32);
        c.register_arc::<dyn Port>(Arc::new(A));
        assert_eq!(*c.resolve::<u32>().unwrap(), 5);
        assert_eq!(c.resolve::<dyn Port>().unwrap().name(), "A");
        assert!(c.resolve::<String>().is_none());
    }

    #[test]
    #[should_panic(expected = "already registered")]
    fn duplicate_registration_panics() {
        let mut c = Container::new();
        c.register_arc::<dyn Port>(Arc::new(A));
        c.register_arc::<dyn Port>(Arc::new(B));
    }

    #[test]
    fn override_replaces_explicitly() {
        let mut c = Container::new();
        c.register_arc::<dyn Port>(Arc::new(A));
        c.override_arc::<dyn Port>(Arc::new(B));
        assert_eq!(c.resolve::<dyn Port>().unwrap().name(), "B");
    }

    #[test]
    #[should_panic(expected = "more than one module")]
    fn merge_with_overlap_panics() {
        let mut a = Container::new();
        a.register(1_u8);
        let mut b = Container::new();
        b.register(2_u8);
        a.merge(b);
    }
}
