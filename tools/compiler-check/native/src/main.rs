//! Force the linker to pull native objects from each archive.
fn main() {
    aws_lc_sys::init();
    let digest = ring::digest::digest(&ring::digest::SHA256, b"");
    assert_eq!(&digest.as_ref()[..4], &[0xe3, 0xb0, 0xc4, 0x42]);
    // SAFETY: Both library version queries have no preconditions.
    unsafe {
        assert!(libsqlite3_sys::sqlite3_libversion_number() >= 3_000_000);
        assert!(zstd_sys::ZSTD_versionNumber() >= 10_000);
    }
}
