// The two forced inline calls exercise nested S_INLINESITE records even
// at -O0. Keeping the helper in a second object preserves the call sites
// and the live local variables when compiling at -O2.
#ifdef BUILD_HELPER
int transform(int value) { return value + 7; }
#else
int transform(int value);

__forceinline int product(int value) {
    int transformed = transform(value);
    return transformed * value;
}

__forceinline int combine(int left, int right) {
    int result = product(right);
    int extra = transform(left);
    return result + extra;
}

int calculate(int left, int right, int offset) {
    int result = combine(left, right);
    return result + offset;
}
#endif
