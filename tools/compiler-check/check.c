/* Keep the TLS access externally visible so -fPIC needs a dynamic lookup. */
__thread int counter;
int increment(void) { return ++counter; }

static int answer(void) { return 42; }
static int (*resolve(void))(void) { return answer; }
int dispatch(void) __attribute__((ifunc("resolve")));

/* This has no incoming references. --gc-sections must preserve it. */
__attribute__((used, retain, section(".registrations")))
const int registration = 7;

__asm__(".extern optional_function\n"
        ".pushsection .build_only,\"e\",@progbits\n"
        ".byte 1\n.popsection");

int main(void) {
    return increment() != 1 || increment() != 2 || dispatch() != 42;
}
