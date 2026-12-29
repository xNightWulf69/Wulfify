package com.wulfify.mobile

// What is typed in a search box: words to look for, and "--name" for what to leave out (the same as in the
// desktop app).
//
//   --Eminem --Jessie Reyez        everything without either of them
//   love --Taylor Swift            "love", but nothing by Taylor Swift
//
// A name runs until the next "--", so it can have spaces. A single dash is just part of the text.
class SearchQuery(typed: String) {
    val find: String
    val not: List<String>
    val isEmpty: Boolean get() = find.isEmpty() && not.isEmpty()

    init {
        // Some keyboards turn -- into one long dash.
        val s = LONG_DASH.replace(typed.lowercase(), "$1--")
        val marks = MARK.findAll(s).map { it.range.last - 1 }.toList()
        find = half(if (marks.isEmpty()) s else s.substring(0, marks[0]))
        not = marks.mapIndexed { k, i -> half(s.substring(i, marks.getOrElse(k + 1) { s.length }).trimStart('-')) }.filter { it.isNotEmpty() }
    }

    // Has what is looked for, and nothing that was left out.
    fun matches(vararg texts: String): Boolean = (find.isEmpty() || texts.any { it.lowercase().contains(find) }) && !hides(*texts)

    // Whole words only: "--Ye" must not quietly hide "Yesterday" too.
    fun hides(vararg texts: String): Boolean = not.isNotEmpty() && texts.any { t ->
        val low = t.lowercase()
        not.any { n ->
            var at = low.indexOf(n)
            var hit = false
            while (at >= 0 && !hit) {
                val end = at + n.length
                hit = (at == 0 || !low[at - 1].isLetterOrDigit()) && (end >= low.length || !low[end].isLetterOrDigit())
                at = low.indexOf(n, at + 1)
            }
            hit
        }
    }

    companion object {
        private val LONG_DASH = Regex("(^|\\s)[\\u2013\\u2014](?=\\S)")
        private val MARK = Regex("(^|\\s)--")

        // Half way through typing "--": the first dash should not empty the list for a moment.
        private fun half(s: String): String {
            val t = s.trim()
            return if (t == "-") "" else t.removeSuffix(" -").trim()
        }
    }
}
