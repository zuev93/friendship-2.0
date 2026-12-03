/// Moves a zero-sized value into a `'static` place.
///
/// The bus links own only peripheral and pin tokens, which are zero-sized, but
/// their type names every pin, so a `static` for them can only be written where
/// the concrete pins are known. This lets a generic constructor keep the link
/// internal and hand out `&'static mut dyn Bus` anyway.
pub fn leak_zst<T>(value: T) -> &'static mut T {
    const { assert!(core::mem::size_of::<T>() == 0) };
    core::mem::forget(value);
    // SAFETY: a zero-sized `T` occupies no memory, so a dangling, aligned
    // pointer is valid for it and any number of `&mut` to it cannot overlap.
    unsafe { core::ptr::NonNull::<T>::dangling().as_mut() }
}
