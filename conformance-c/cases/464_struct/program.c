struct S { unsigned char a; unsigned int b; };
int f(void) { struct S s; s.b = 7; s.a = 1; return s.b; }
