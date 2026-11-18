<?php

use PHPUnit\Framework\TestCase;

final class CalcTest extends TestCase
{
    public function testAdds(): void
    {
        $this->assertSame(2, 1 + 1);
    }

    public function testSubtracts(): void
    {
        $this->assertSame(1, 2 - 1);
    }
}
