# Case 225: call precondition safety capture (kills M02)

Callee g(a,b) requires a+b <= 250; caller params (b,a) collide with callee names.
Call g(b,a) with caller b==1, a==200: correct safety is safe(1+200)=201<=255 (holds),
precondition 1+200=201<=250 (holds) => proved.
Sequential substitution of the SAFETY formula (M02) turns it into safe(a+a)=
safe(400)=400>255 => refuted. Hand derivation: proved, exit 0.
