// No target sysroot needed. Exercise calls, data references, vectorization,
// frame descriptions and register-like function names in generated assembly.
extern unsigned int external;
extern unsigned int f1(unsigned int);

unsigned int read_and_call(unsigned int x) {
    return f1(x < external ? x : external) + 1;
}

unsigned int total(const unsigned int *values, unsigned int n) {
    unsigned int sum = 0;
    for (unsigned int i = 0; i < n; ++i)
        sum += values[i];
    return sum;
}

#ifdef __ELF__
__thread unsigned int count;
unsigned int increment(unsigned int n) {
    count += n;
    return count;
}
#endif
