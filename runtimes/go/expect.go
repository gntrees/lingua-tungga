// Package lt is the Lingua Tungga runtime (expect).
package lt

// --- Test assertions -------------------------------------------------------

func ExpectEqual(actual any, expected any) {
	if !Eq(actual, expected) {
		panic("assertion failed: expected " + Disp(expected) + ", got " + Disp(actual))
	}
}

func ExpectNotEqual(actual any, expected any) {
	if Eq(actual, expected) {
		panic("assertion failed: expected " + Disp(actual) + " to differ from " + Disp(expected))
	}
}

func ExpectTrue(value bool) {
	if !value {
		panic("assertion failed: expected true")
	}
}

func ExpectFalse(value bool) {
	if value {
		panic("assertion failed: expected false")
	}
}

func ExpectContains(ok bool, needle any) {
	if !ok {
		panic("assertion failed: expected container to contain " + Disp(needle))
	}
}


func ExpectSome(value Variant) {
	if value.Tag != "some" {
		panic("assertion failed: expected Some(_), got " + Disp(value))
	}
}

func ExpectNone(value Variant) {
	if value.Tag != "none" {
		panic("assertion failed: expected None, got " + Disp(value))
	}
}

func ExpectOk(value Variant) {
	if value.Tag != "ok" {
		panic("assertion failed: expected Ok(_), got " + Disp(value))
	}
}

func ExpectErr(value Variant) {
	if value.Tag != "err" {
		panic("assertion failed: expected Err(_), got " + Disp(value))
	}
}
