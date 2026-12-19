# PadLink ⇄ Crossbar OS protocol (v1)

`padlinkd` listens on **UDP 47800** (change in `/etc/sv/padlinkd/conf`).

## Discovery (auto-detect the console)
Phone broadcasts the ASCII text `PADLINK?` to `255.255.255.255:47800`.
Each Crossbar OS box answers `PADLINK! <hostname> <version> <port>`.

## Controller state — 20 bytes, little-endian, send at ~120 Hz (or on change + every 100 ms)

| offset | type | field |
|---|---|---|
| 0 | 2×u8 | magic `P` `L` |
| 2 | u8 | version = `1` |
| 3 | u8 | slot 0–3 (one virtual pad per slot = local multiplayer) |
| 4 | u32 | buttons bitmask |
| 8 | i16 | left stick X (−32768…32767) |
| 10 | i16 | left stick Y (up = negative) |
| 12 | i16 | right stick X |
| 14 | i16 | right stick Y |
| 16 | i16 | L2 (0…32767) |
| 18 | i16 | R2 (0…32767) |

Button bits: 0 Cross · 1 Circle · 2 Square · 3 Triangle · 4 L1 · 5 R1 · 6 L3 · 7 R3 · 8 Select · 9 Start · 10 PS/Home · 11 Up · 12 Down · 13 Left · 14 Right

If packets stop for 0.75 s every input is released (no stuck buttons); after 2 min the virtual pad is removed.

The virtual pad reports itself as an **Xbox 360 pad (045e:028e)** with the exact xpad layout, so SDL, PCSX2, DuckStation, Dolphin, PPSSPP, RPCS3 and Crossbar map it automatically.

## Kotlin sender for the PadLink app

```kotlin
import java.net.*
import java.nio.*

class PadLinkSender(private val slot: Int = 0, private val port: Int = 47800) {
    private val sock = DatagramSocket().apply { broadcast = true; soTimeout = 800 }
    var target: InetAddress? = null

    /** Finds a Crossbar OS console on the Wi-Fi. Call off the main thread. */
    fun discover(): String? {
        val q = "PADLINK?".toByteArray()
        sock.send(DatagramPacket(q, q.size, InetAddress.getByName("255.255.255.255"), port))
        val buf = ByteArray(128); val p = DatagramPacket(buf, buf.size)
        return try { sock.receive(p); target = p.address; String(buf, 0, p.length) }
               catch (e: SocketTimeoutException) { null }
    }

    fun send(buttons: Int, lx: Int, ly: Int, rx: Int, ry: Int, l2: Int, r2: Int) {
        val t = target ?: return
        val b = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .put('P'.code.toByte()).put('L'.code.toByte()).put(1).put(slot.toByte())
            .putInt(buttons)
            .putShort(lx.toShort()).putShort(ly.toShort())
            .putShort(rx.toShort()).putShort(ry.toShort())
            .putShort(l2.toShort()).putShort(r2.toShort())
        sock.send(DatagramPacket(b.array(), 20, t, port))
    }
}
```
