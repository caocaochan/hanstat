package io.github.caocaochan.hanstat

/**
 * 256 short (3–6 letter) danmei-themed words for manual LAN pairing codes (3 words = 24 bits).
 * Must stay byte-for-byte identical to `hanstat_reading_core::lan::DANMEI_WORDS` on desktop.
 */
internal object LanPairingWords {
    val WORDS: List<String> = listOf(
        // Iconic danmei & relationship terms (32)
        "shizun", "gege", "didi", "shidi", "shifu", "gong", "shou", "baobei",
        "ship", "canon", "trope", "angst", "fluff", "sweet", "knife", "candy",
        "sugar", "honey", "blush", "smile", "kiss", "hug", "gaze", "vow",
        "oath", "fate", "bond", "trust", "wish", "secret", "dream", "heart",
        // Xianxia & cultivation (32)
        "jade", "lotus", "sword", "dao", "sect", "peak", "cloud", "mist",
        "crane", "pill", "core", "aura", "soul", "spirit", "realm", "abyss",
        "void", "seal", "charm", "robe", "sleeve", "ribbon", "veil", "elder",
        "master", "demon", "ghost", "fox", "dragon", "sage", "array", "elixir",
        // Flora, nature & weather (32)
        "plum", "peach", "peony", "orchid", "pine", "bamboo", "willow", "cassia",
        "petal", "bloom", "rose", "lily", "iris", "maple", "thorn", "vine",
        "moss", "snow", "frost", "dew", "rain", "wind", "storm", "flame",
        "ember", "ash", "moon", "star", "dawn", "dusk", "night", "spring",
        // Music, arts, scholarly & objects (32)
        "guqin", "flute", "lute", "zither", "bell", "drum", "song", "tune",
        "brush", "ink", "scroll", "paper", "poem", "verse", "letter", "fan",
        "silk", "gauze", "pearl", "amber", "coral", "ivory", "agate", "mirror",
        "comb", "pin", "sash", "cloak", "mask", "lamp", "candle", "smoke",
        // Historical, court & wuxia (32)
        "prince", "duke", "king", "lord", "heir", "envoy", "guard", "knight",
        "rogue", "hero", "bandit", "spy", "monk", "noble", "court", "throne",
        "crown", "edict", "banner", "palace", "manor", "inn", "tavern", "gate",
        "wall", "steed", "horse", "camp", "truce", "honor", "mercy", "blade",
        // Weapons, places & tea/wine (32)
        "spear", "bow", "arrow", "whip", "dagger", "chain", "cage", "scar",
        "knot", "tassel", "pouch", "token", "coin", "tael", "gold", "silver",
        "bronze", "wine", "tea", "cup", "jar", "bowl", "cake", "bun",
        "soup", "pear", "cave", "cliff", "grove", "lake", "river", "ferry",
        // Landmarks, creatures & animals (32)
        "boat", "bridge", "tower", "shrine", "temple", "altar", "garden", "alley",
        "roof", "tiger", "deer", "koi", "carp", "rabbit", "bunny", "cat",
        "kitten", "wolf", "hound", "crow", "raven", "swan", "dove", "moth",
        "cicada", "snake", "bird", "wing", "plume", "fang", "claw", "tail",
        // Quick transmigration, unlimited flow, modern, ABO & interstellar (32)
        "system", "host", "quest", "task", "plot", "arc", "extra", "novel",
        "book", "page", "tale", "story", "boss", "actor", "idol", "stage",
        "script", "film", "campus", "dorm", "bike", "coffee", "scarf", "coat",
        "key", "train", "neon", "alpha", "omega", "scent", "mecha", "orbit",
    )

    private val WORD_SET: Set<String> = WORDS.toHashSet()
    private val SPLIT_REGEX = Regex("[^a-zA-Z]+")

    sealed interface ParseResult {
        data class Valid(val canonical: String, val words: List<String>) : ParseResult
        data class Invalid(val message: String) : ParseResult
    }

    /** Parse a user-entered 3-word danmei code into canonical `word1-word2-word3`. */
    fun parse(input: String): ParseResult {
        val tokens = splitTokens(input)
        if (tokens.size != 3) {
            return ParseResult.Invalid("Enter all 3 words from the pairing code on desktop.")
        }
        for (word in tokens) {
            if (word !in WORD_SET) {
                val hint = closestWord(word)
                return if (hint != null) {
                    ParseResult.Invalid("Unknown word \"$word\" — did you mean \"$hint\"?")
                } else {
                    ParseResult.Invalid("Unknown word \"$word\" — check the 3-word code on desktop.")
                }
            }
        }
        return ParseResult.Valid(tokens.joinToString("-"), tokens)
    }

    fun splitTokens(input: String): List<String> =
        input.trim().split(SPLIT_REGEX).filter { it.isNotEmpty() }.map { it.lowercase() }

    /**
     * Suggest matching words for the word currently being typed at the end of [input].
     * Returns empty once 3 complete valid words are already entered.
     */
    fun suggestionsForInput(input: String, limit: Int = 5): List<String> {
        val trimmedStart = input.trimStart()
        if (trimmedStart.isEmpty()) return emptyList()
        if (trimmedStart.startsWith("yedu://", ignoreCase = true)) return emptyList()
        val endsWithSep = trimmedStart.last().let { !it.isLetter() }
        val tokens = splitTokens(trimmedStart)
        if (endsWithSep || tokens.size > 3) return emptyList()
        val active = tokens.lastOrNull() ?: return emptyList()
        if (tokens.size == 3 && active in WORD_SET) return emptyList()
        val exact = WORDS.filter { it == active }
        val prefix = WORDS.filter { it.startsWith(active) && it != active }
        return (exact + prefix).take(limit)
    }

    /** Replace the active trailing partial word with [chosen] and append a space if more words remain. */
    fun applySuggestion(input: String, chosen: String): String {
        val tokens = splitTokens(input).toMutableList()
        if (tokens.isEmpty()) {
            return "$chosen "
        }
        val endsWithSep = input.isNotEmpty() && !input.last().isLetter()
        if (endsWithSep) {
            if (tokens.size < 3) tokens.add(chosen)
        } else {
            tokens[tokens.lastIndex] = chosen
        }
        val joined = tokens.joinToString(" ")
        return if (tokens.size < 3) "$joined " else joined
    }

    fun closestWord(word: String): String? {
        var best: String? = null
        var bestDist = Int.MAX_VALUE
        for (candidate in WORDS) {
            val d = levenshtein(word, candidate)
            if (d <= 2 && d < bestDist) {
                bestDist = d
                best = candidate
            }
        }
        return best
    }

    private fun levenshtein(a: String, b: String): Int {
        var prev = IntArray(b.length + 1) { it }
        var curr = IntArray(b.length + 1)
        for (i in a.indices) {
            curr[0] = i + 1
            for (j in b.indices) {
                val cost = if (a[i] == b[j]) 0 else 1
                curr[j + 1] = minOf(prev[j + 1] + 1, curr[j] + 1, prev[j] + cost)
            }
            val tmp = prev
            prev = curr
            curr = tmp
        }
        return prev[b.length]
    }
}
