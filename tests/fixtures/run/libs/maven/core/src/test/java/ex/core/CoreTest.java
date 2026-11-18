package ex.core;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;

class CoreTest {
    @Test void adds() {
        assertEquals(2, Core.one() + 1);
    }

    @Test void one() {
        assertEquals(1, Core.one());
    }
}
