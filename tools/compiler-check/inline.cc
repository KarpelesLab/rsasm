// G++ uses STB_GNU_UNIQUE for an inline variable with external linkage.
inline int shared = 42;
int *address() { return &shared; }
int main() { return *address() != 42; }
