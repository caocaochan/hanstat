package io.github.caocaochan.hanstat.jjwxc

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.Charset
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt
import org.json.JSONObject

internal data class FontDecodeResult(
    val fontName: String,
    val map: Map<Char, Char>,
    val exactMatches: Int,
    val fallbackMatches: Int,
    val unmapped: Int,
    val elapsedMs: Long,
)

internal class JjwxcFontDecoder(private val context: Context) {
    private val exactHashToChar: Map<String, Char> by lazy { loadExactHashMap() }
    private val fontCache = ConcurrentHashMap<String, Map<Char, Char>>()
    private val refLock = Any()
    @Volatile
    private var tier1Ref: List<Pair<Char, FloatArray>>? = null

    fun decodeText(raw: String, map: Map<Char, Char>): String {
        if (raw.isEmpty()) return raw
        val sb = StringBuilder(raw.length)
        for (ch in raw) {
            if (ch == '\u200C' || ch == '\u200B' || ch == '\uFEFF') continue
            sb.append(map[ch] ?: ch)
        }
        return sb.toString()
    }

    fun decodeFont(fontName: String, neededPua: Set<Char>, userAgent: String): FontDecodeResult {
        val t0 = System.nanoTime()
        if (neededPua.isEmpty()) {
            return FontDecodeResult(fontName, emptyMap(), 0, 0, 0, 0L)
        }
        fontCache[fontName]?.let { cached ->
            if (neededPua.all { it in cached }) {
                val ms = (System.nanoTime() - t0) / 1_000_000L
                return FontDecodeResult(fontName, cached, neededPua.size, 0, 0, ms)
            }
        }

        val ttfBytes = downloadTtf(fontName, userAgent)
        val cpToHash = parseTtfGlyfHashes(ttfBytes)
        val result = HashMap<Char, Char>(cpToHash.size)
        val missingPua = ArrayList<Char>()
        var exactMatches = 0

        for ((cp, hash) in cpToHash) {
            if (cp !in 0xE000..0xF8FF) continue
            val ch = cp.toChar()
            val mapped = exactHashToChar[hash]
            if (mapped != null) {
                result[ch] = mapped
                if (ch in neededPua) exactMatches++
            } else if (ch in neededPua) {
                missingPua.add(ch)
            }
        }

        var fallbackMatches = 0
        var unmapped = 0
        if (missingPua.isNotEmpty()) {
            val fallback = decodeViaNativeCanvas(ttfBytes, missingPua)
            for (ch in missingPua) {
                val mapped = fallback[ch]
                if (mapped != null) {
                    result[ch] = mapped
                    fallbackMatches++
                } else {
                    unmapped++
                }
            }
        }

        // Also count any needed PUA absent from cmap entirely
        for (ch in neededPua) {
            if (ch !in result && ch !in missingPua) unmapped++
        }

        fontCache[fontName] = result
        val ms = (System.nanoTime() - t0) / 1_000_000L
        return FontDecodeResult(fontName, result, exactMatches, fallbackMatches, unmapped, ms)
    }

    private fun loadExactHashMap(): Map<String, Char> {
        val text = context.assets.open("jjwxc/glyf_map.json").bufferedReader(Charsets.UTF_8).use { it.readText() }
        val json = JSONObject(text)
        val out = HashMap<String, Char>(json.length())
        val keys = json.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            val value = json.optString(key)
            if (value.isNotEmpty()) out[key] = value[0]
        }
        return out
    }

    private fun downloadTtf(fontName: String, userAgent: String): ByteArray {
        val url = URL("https://static.jjwxc.net/tmp/fonts/$fontName.ttf?h=m.jjwxc.net")
        val conn = (url.openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 20_000
            setRequestProperty("User-Agent", userAgent)
            setRequestProperty("Referer", "https://m.jjwxc.net/")
            setRequestProperty("Accept", "*/*")
        }
        try {
            val code = conn.responseCode
            if (code !in 200..299) error("Font HTTP $code for $fontName.ttf")
            return conn.inputStream.use { it.readBytes() }
        } finally {
            conn.disconnect()
        }
    }

    /**
     * Parses a TrueType binary directly (head, maxp, loca, glyf, cmap format 4) and
     * returns codePoint -> 16-hex-char SHA-256 of the raw glyf slice.
     */
    private fun parseTtfGlyfHashes(data: ByteArray): Map<Int, String> {
        val buf = ByteBuffer.wrap(data).order(ByteOrder.BIG_ENDIAN)
        val numTables = buf.getShort(4).toInt() and 0xFFFF
        val tables = HashMap<String, Pair<Int, Int>>(numTables)
        for (i in 0 until numTables) {
            val entry = 12 + i * 16
            val tag = String(data, entry, 4, Charsets.US_ASCII)
            val offset = buf.getInt(entry + 8)
            val length = buf.getInt(entry + 12)
            tables[tag] = offset to length
        }
        val headOff = tables["head"]?.first ?: error("Missing head table")
        val maxpOff = tables["maxp"]?.first ?: error("Missing maxp table")
        val locaOff = tables["loca"]?.first ?: error("Missing loca table")
        val glyfOff = tables["glyf"]?.first ?: error("Missing glyf table")
        val cmapOff = tables["cmap"]?.first ?: error("Missing cmap table")

        val indexToLocFormat = buf.getShort(headOff + 50).toInt()
        val numGlyphs = buf.getShort(maxpOff + 4).toInt() and 0xFFFF
        val glyphOffsets = IntArray(numGlyphs + 1)
        for (g in 0..numGlyphs) {
            glyphOffsets[g] = if (indexToLocFormat == 0) {
                (buf.getShort(locaOff + g * 2).toInt() and 0xFFFF) * 2
            } else {
                buf.getInt(locaOff + g * 4)
            }
        }

        val numSubtables = buf.getShort(cmapOff + 2).toInt() and 0xFFFF
        var subOff = -1
        for (i in 0 until numSubtables) {
            val rec = cmapOff + 4 + i * 8
            val platformId = buf.getShort(rec).toInt() and 0xFFFF
            val encodingId = buf.getShort(rec + 2).toInt() and 0xFFFF
            val relOff = buf.getInt(rec + 4)
            if (platformId == 3 && (encodingId == 1 || encodingId == 10)) {
                subOff = cmapOff + relOff
                if (encodingId == 1) break
            }
        }
        if (subOff < 0) error("No Unicode cmap subtable")
        val format = buf.getShort(subOff).toInt() and 0xFFFF
        if (format != 4) error("Unsupported cmap format $format")

        val segCount = (buf.getShort(subOff + 6).toInt() and 0xFFFF) / 2
        val endBase = subOff + 14
        val startBase = endBase + segCount * 2 + 2
        val deltaBase = startBase + segCount * 2
        val rangeOffBase = deltaBase + segCount * 2

        val sha = MessageDigest.getInstance("SHA-256")
        val out = HashMap<Int, String>(256)
        for (s in 0 until segCount) {
            val startCode = buf.getShort(startBase + s * 2).toInt() and 0xFFFF
            val endCode = buf.getShort(endBase + s * 2).toInt() and 0xFFFF
            if (startCode == 0xFFFF) break
            val idDelta = buf.getShort(deltaBase + s * 2).toInt()
            val idRangeOffset = buf.getShort(rangeOffBase + s * 2).toInt() and 0xFFFF
            for (cp in startCode..endCode) {
                val gid = if (idRangeOffset == 0) {
                    (cp + idDelta) and 0xFFFF
                } else {
                    val addr = rangeOffBase + s * 2 + idRangeOffset + (cp - startCode) * 2
                    val rawGid = buf.getShort(addr).toInt() and 0xFFFF
                    if (rawGid == 0) 0 else (rawGid + idDelta) and 0xFFFF
                }
                if (gid in 1 until numGlyphs) {
                    val start = glyphOffsets[gid]
                    val end = glyphOffsets[gid + 1]
                    if (end > start && glyfOff + end <= data.size) {
                        sha.reset()
                        sha.update(data, glyfOff + start, end - start)
                        val digest = sha.digest()
                        out[cp] = buildString(16) {
                            for (b in 0 until 8) {
                                val v = digest[b].toInt() and 0xFF
                                append("0123456789abcdef"[v ushr 4])
                                append("0123456789abcdef"[v and 0x0F])
                            }
                        }
                    }
                }
            }
        }
        return out
    }

    private fun decodeViaNativeCanvas(ttfBytes: ByteArray, targets: List<Char>): Map<Char, Char> {
        val tmp = File.createTempFile("jjwxc-font-", ".ttf", context.cacheDir)
        val customTypeface = try {
            tmp.writeBytes(ttfBytes)
            Typeface.createFromFile(tmp)
        } finally {
            tmp.delete()
        }
        val refs = getOrBuildTier1Fingerprints()
        val refChars = refs.mapTo(HashSet(refs.size)) { it.first }
        val customVecs = targets.mapNotNull { ch ->
            renderFingerprint(ch, customTypeface)?.let { ch to it }
        }
        val best = HashMap<Char, Pair<Char, Float>>(customVecs.size)
        for ((pua, vec) in customVecs) {
            var bestSim = -1f
            var bestCh = '\u0000'
            for ((cand, rv) in refs) {
                val sim = dot(vec, rv)
                if (sim > bestSim) {
                    bestSim = sim
                    bestCh = cand
                }
            }
            best[pua] = bestCh to bestSim
        }

        // Tier 2 scan over remaining CJK Unified Ideographs only if any glyph is below 0.89
        val low = customVecs.filter { (best[it.first]?.second ?: 0f) < 0.89f }
        if (low.isNotEmpty()) {
            val sysPaint = makePaint(Typeface.SANS_SERIF)
            val bmp = Bitmap.createBitmap(RenderSize, RenderSize, Bitmap.Config.ALPHA_8)
            val canvas = Canvas(bmp)
            val pixels = ByteArray(RenderSize * RenderSize)
            try {
                for (cp in 0x4E00..0x9FFF) {
                    val ch = cp.toChar()
                    if (ch in refChars) continue
                    val rv = renderFingerprintInto(ch, sysPaint, bmp, canvas, pixels) ?: continue
                    for ((pua, vec) in low) {
                        val sim = dot(vec, rv)
                        val cur = best[pua]
                        if (cur == null || sim > cur.second) best[pua] = ch to sim
                    }
                }
            } finally {
                bmp.recycle()
            }
        }

        val out = HashMap<Char, Char>(best.size)
        for ((pua, hit) in best) {
            if (hit.second >= 0.82f && hit.first != '\u0000') out[pua] = hit.first
        }
        return out
    }

    private fun getOrBuildTier1Fingerprints(): List<Pair<Char, FloatArray>> {
        tier1Ref?.let { return it }
        synchronized(refLock) {
            tier1Ref?.let { return it }
            val cacheFile = File(context.cacheDir, "jjwxc-ref-fps-v1.bin")
            val loaded = runCatching { readRefCache(cacheFile) }.getOrNull()
            if (loaded != null && loaded.size > 3000) {
                tier1Ref = loaded
                return loaded
            }
            val built = buildTier1Fingerprints()
            runCatching { writeRefCache(cacheFile, built) }
            tier1Ref = built
            return built
        }
    }

    private fun buildTier1Fingerprints(): List<Pair<Char, FloatArray>> {
        val gb = Charset.forName("GB18030")
        val bytes = ByteArray(7510)
        var pos = 0
        for (hi in 0xB0..0xD7) {
            val maxLo = if (hi == 0xD7) 0xF9 else 0xFE
            for (lo in 0xA1..maxLo) {
                bytes[pos++] = hi.toByte()
                bytes[pos++] = lo.toByte()
            }
        }
        val chars = String(bytes, 0, pos, gb).toCharArray().distinct().filter { it in '\u4E00'..'\u9FFF' }
        val paint = makePaint(Typeface.SANS_SERIF)
        val bmp = Bitmap.createBitmap(RenderSize, RenderSize, Bitmap.Config.ALPHA_8)
        val canvas = Canvas(bmp)
        val pixels = ByteArray(RenderSize * RenderSize)
        val list = ArrayList<Pair<Char, FloatArray>>(chars.size)
        try {
            for (ch in chars) {
                renderFingerprintInto(ch, paint, bmp, canvas, pixels)?.let { list.add(ch to it) }
            }
        } finally {
            bmp.recycle()
        }
        return list
    }

    private fun readRefCache(file: File): List<Pair<Char, FloatArray>>? {
        if (!file.isFile) return null
        DataInputStream(file.inputStream().buffered()).use { input ->
            if (input.readInt() != CacheMagic) return null
            val count = input.readInt()
            val out = ArrayList<Pair<Char, FloatArray>>(count)
            val tmp = ByteArray(GridLen)
            for (i in 0 until count) {
                val ch = input.readChar()
                input.readFully(tmp)
                val vec = FloatArray(GridLen)
                var normSq = 0f
                for (j in 0 until GridLen) {
                    val v = (tmp[j].toInt() and 0xFF) / 255f
                    vec[j] = v
                    normSq += v * v
                }
                if (normSq > 1e-6f) {
                    val inv = 1f / sqrt(normSq)
                    for (j in 0 until GridLen) vec[j] *= inv
                    out.add(ch to vec)
                }
            }
            return out
        }
    }

    private fun writeRefCache(file: File, items: List<Pair<Char, FloatArray>>) {
        val tmp = File(file.parentFile, "${file.name}.tmp")
        DataOutputStream(tmp.outputStream().buffered()).use { out ->
            out.writeInt(CacheMagic)
            out.writeInt(items.size)
            val quantized = ByteArray(GridLen)
            for ((ch, vec) in items) {
                out.writeChar(ch.code)
                var peak = 1e-6f
                for (v in vec) if (v > peak) peak = v
                for (j in 0 until GridLen) {
                    quantized[j] = ((vec[j] / peak) * 255f).toInt().coerceIn(0, 255).toByte()
                }
                out.write(quantized)
            }
        }
        if (file.exists()) file.delete()
        tmp.renameTo(file)
    }

    private fun makePaint(typeface: Typeface): Paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        this.typeface = typeface
        textSize = 36f
        color = Color.WHITE
        textAlign = Paint.Align.CENTER
    }

    private fun renderFingerprint(ch: Char, typeface: Typeface): FloatArray? {
        val bmp = Bitmap.createBitmap(RenderSize, RenderSize, Bitmap.Config.ALPHA_8)
        val canvas = Canvas(bmp)
        val pixels = ByteArray(RenderSize * RenderSize)
        return try {
            renderFingerprintInto(ch, makePaint(typeface), bmp, canvas, pixels)
        } finally {
            bmp.recycle()
        }
    }

    private fun renderFingerprintInto(
        ch: Char,
        paint: Paint,
        bmp: Bitmap,
        canvas: Canvas,
        pixels: ByteArray,
    ): FloatArray? {
        bmp.eraseColor(0)
        val fm = paint.fontMetrics
        val baseline = RenderSize / 2f - (fm.ascent + fm.descent) / 2f
        canvas.drawText(ch.toString(), RenderSize / 2f, baseline, paint)
        bmp.copyPixelsToBuffer(ByteBuffer.wrap(pixels))

        var minX = RenderSize
        var minY = RenderSize
        var maxX = -1
        var maxY = -1
        for (y in 0 until RenderSize) {
            val row = y * RenderSize
            for (x in 0 until RenderSize) {
                if ((pixels[row + x].toInt() and 0xFF) > 20) {
                    if (x < minX) minX = x
                    if (x > maxX) maxX = x
                    if (y < minY) minY = y
                    if (y > maxY) maxY = y
                }
            }
        }
        if (maxX < minX) return null
        val bw = (maxX - minX + 1).toFloat()
        val bh = (maxY - minY + 1).toFloat()
        val span = max(max(bw, bh), 20f)
        val cx = (minX + maxX) / 2f
        val cy = (minY + maxY) / 2f
        val half = span / 2f

        val vec = FloatArray(GridLen)
        var normSq = 0f
        for (gy in 0 until GridDim) {
            val py0 = max(0, floor(cy - half + (gy.toFloat() / GridDim) * span).toInt())
            val py1 = min(RenderSize - 1, floor(cy - half + ((gy + 1).toFloat() / GridDim) * span).toInt())
            for (gx in 0 until GridDim) {
                val px0 = max(0, floor(cx - half + (gx.toFloat() / GridDim) * span).toInt())
                val px1 = min(RenderSize - 1, floor(cx - half + ((gx + 1).toFloat() / GridDim) * span).toInt())
                var sum = 0
                var cnt = 0
                for (py in py0..py1) {
                    val row = py * RenderSize
                    for (px in px0..px1) {
                        sum += pixels[row + px].toInt() and 0xFF
                        cnt++
                    }
                }
                val v = if (cnt > 0) sum / (cnt * 255f) else 0f
                vec[gy * GridDim + gx] = v
                normSq += v * v
            }
        }
        if (normSq < 1e-6f) return null
        val inv = 1f / sqrt(normSq)
        for (i in 0 until GridLen) vec[i] *= inv
        return vec
    }

    private fun dot(a: FloatArray, b: FloatArray): Float {
        var s = 0f
        for (i in a.indices) s += a[i] * b[i]
        return s
    }

    companion object {
        private const val RenderSize = 48
        private const val GridDim = 16
        private const val GridLen = GridDim * GridDim
        private const val CacheMagic = 0x4A4A4650 // "JJFP"
    }
}
