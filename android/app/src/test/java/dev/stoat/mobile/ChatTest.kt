package dev.stoat.mobile

import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.font.FontWeight
import org.commonmark.ext.gfm.tables.TableBlock
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.Heading
import org.commonmark.node.OrderedList
import org.junit.Assert.*
import org.junit.Test

class ChatTest {
    @Test
    fun responseHasHeadingsTablesListsAndLiteralCode() {
        val doc = markdownParser.parse(
            """
            ## 进度

            | 项目 | 状态 |
            | :-- | --: |
            | A | 完成 |

            2. **测试**
            3. [链接](https://example.org/)

            ```kotlin
            print("**test**")
            ```
            """.trimIndent()
        )
        val heading = doc.firstChild as Heading
        assertEquals(2, heading.level)
        val table = heading.next as TableBlock
        assertEquals("完成", inlineText(table.lastChild.firstChild.lastChild, Palette(false)).text)
        val list = table.next as OrderedList
        assertEquals(2, list.markerStartNumber)
        val first = inlineText(list.firstChild.firstChild, Palette(true))
        assertEquals(FontWeight.Bold, first.spanStyles.single().item.fontWeight)
        val code = list.next as FencedCodeBlock
        assertEquals("kotlin", code.info)
        assertEquals("print(\"**test**\")\n", code.literal)
    }

    @Test
    fun onlyWebLinksAreClickable() {
        val text = inlineText(
            markdownParser.parse(
                "[主页](https://example.org/stoat) http://example.org [本地](file:///etc/hosts) " +
                    "[脚本](javascript:alert) [命令](intent://open) `https://example.org/code`"
            ).firstChild,
            Palette(false),
        )
        assertEquals(
            listOf("https://example.org/stoat", "http://example.org"),
            text.getLinkAnnotations(0, text.length).map { (it.item as LinkAnnotation.Url).url },
        )
        assertEquals("主页 http://example.org 本地 脚本 命令 https://example.org/code", text.text)
    }

    @Test
    fun effortFollowsTheModelCapabilities() {
        val option = ModelOption("a", "A", listOf("low", "medium", "high"), "medium")
        assertEquals("high", option.effortFor("high"))
        assertEquals("medium", option.effortFor("xhigh"))
        assertEquals("low", option.copy(defaultEffort = "").effortFor("none"))
        assertEquals("", option.copy(efforts = emptyList()).effortFor("high"))
    }

    @Test
    fun workspaceUsesAvailableAgentAndLocalPreferenceBeforeHostDefault() {
        val programs = listOf("claude", "codex", "pi", "terminal")
        val host = Host("", true, programs, defaultAgent = "pi")
        val state = Workspace(hosts = listOf(host))
        val override = state.copy(prefs = Preferences(defaultAgents = mapOf("" to "claude")))
        assertEquals("claude", override.initialProgram("", programs))
        assertEquals("pi", state.initialProgram("", programs))
        assertEquals("codex", state.initialProgram("", listOf("claude", "codex")))
        assertEquals("terminal", state.initialProgram("", emptyList()))
    }
}
