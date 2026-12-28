package dev.stoat.mobile

import android.content.ClipData
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.net.URI
import kotlinx.coroutines.launch
import org.commonmark.ext.autolink.AutolinkExtension
import org.commonmark.ext.gfm.strikethrough.Strikethrough
import org.commonmark.ext.gfm.strikethrough.StrikethroughExtension
import org.commonmark.ext.gfm.tables.TableBlock
import org.commonmark.ext.gfm.tables.TableCell
import org.commonmark.ext.gfm.tables.TablesExtension
import org.commonmark.node.*
import org.commonmark.node.Text as Literal
import org.commonmark.parser.Parser

// Render untrusted agent output as Compose text. No embedded browser or remote image requests.
internal val markdownParser: Parser =
    Parser.builder()
        .extensions(listOf(TablesExtension.create(), StrikethroughExtension.create(), AutolinkExtension.create()))
        .maxOpenBlockParsers(16)
        .maxInlineNesting(32)
        .build()

private fun Node.children(): Sequence<Node> = generateSequence(firstChild) { it.next }

internal fun webLink(destination: String): Boolean {
    val uri = runCatching { URI(destination) }.getOrNull() ?: return false
    return uri.scheme?.lowercase() in setOf("https", "http") && !uri.host.isNullOrBlank()
}

internal fun inlineText(node: Node, palette: Palette) = buildAnnotatedString {
    fun visit(parent: Node) {
        for (child in parent.children()) {
            when (child) {
                is Literal -> append(child.literal)
                is SoftLineBreak, is HardLineBreak -> append('\n')
                is HtmlInline -> append(child.literal)
                is Code -> withStyle(SpanStyle(fontFamily = mono, background = palette.line)) {
                    append(child.literal)
                }
                is StrongEmphasis -> withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { visit(child) }
                is Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { visit(child) }
                is Strikethrough -> withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough)) {
                    visit(child)
                }
                is Link, is Image -> {
                    val url = if (child is Link) child.destination else (child as Image).destination
                    if (webLink(url)) {
                        val style = TextLinkStyles(style = SpanStyle(color = palette.accent))
                        withLink(LinkAnnotation.Url(url, style)) {
                            if (child.firstChild == null) append(url) else visit(child)
                        }
                    } else {
                        visit(child)
                    }
                }
                else -> visit(child)
            }
        }
    }
    visit(node)
}

@Composable
internal fun Markdown(source: String, size: Int) {
    val document = remember(source) { markdownParser.parse(source) }
    SelectionContainer { Blocks(document, size) }
}

@Composable
private fun Blocks(root: Node, size: Int) {
    val palette = colors
    val tight = root is ListItem && (root.parent as? ListBlock)?.isTight == true
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(if (tight) Spacing.detailGap else Spacing.itemGap)) {
        for (node in root.children()) {
            when (node) {
                is Heading, is Paragraph -> {
                    val heading = node as? Heading
                    val pointSize = size + (heading?.let { (8 - it.level * 2).coerceAtLeast(1) } ?: 0)
                    Text(
                        remember(node, palette) { inlineText(node, palette) },
                        fontSize = pointSize.sp,
                        fontWeight = if (heading == null) null else FontWeight.SemiBold,
                        lineHeight = (pointSize * 1.55f).sp,
                    )
                }
                is ListBlock -> {
                    val first = (node as? OrderedList)?.markerStartNumber
                    Column(verticalArrangement = Arrangement.spacedBy(if (node.isTight) Spacing.detailGap else Spacing.itemGap)) {
                        for ((index, item) in node.children().withIndex()) {
                            Row {
                                Text(
                                    if (first == null) "•" else "${first + index}.",
                                    Modifier.padding(end = Spacing.controlGap).widthIn(min = 12.dp),
                                    fontSize = size.sp,
                                    lineHeight = (size * 1.55f).sp,
                                )
                                Blocks(item, size)
                            }
                        }
                    }
                }
                is TableBlock -> MarkdownTable(node, size)
                is FencedCodeBlock -> CodePanel(node.literal, node.info.substringBefore(' '), size)
                is IndentedCodeBlock -> CodePanel(node.literal, "", size)
                is HtmlBlock -> Text(node.literal, fontSize = size.sp, lineHeight = (size * 1.55f).sp)
                is ThematicBreak -> HorizontalDivider(color = palette.line)
                is BlockQuote -> Box(
                    Modifier.drawBehind {
                        drawRect(palette.outline, size = Size(3.dp.toPx(), this.size.height))
                    }.padding(start = Spacing.blockGap)
                ) { Blocks(node, size) }
            }
        }
    }
}

@Composable
private fun MarkdownTable(table: TableBlock, size: Int) {
    val palette = colors
    val rows = remember(table) { table.children().flatMap { it.children() }.toList() }
    val columns = rows.firstOrNull()?.children()?.count() ?: return
    if (columns == 0) return
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val width = (maxWidth / columns).coerceAtLeast(104.dp)
        Column(Modifier.horizontalScroll(rememberScrollState())) {
            for (row in rows) {
                Row {
                    for (cell in row.children().filterIsInstance<TableCell>()) {
                        val align = when (cell.alignment) {
                            TableCell.Alignment.RIGHT -> TextAlign.End
                            TableCell.Alignment.CENTER -> TextAlign.Center
                            else -> TextAlign.Start
                        }
                        Text(
                            remember(cell, palette) { inlineText(cell, palette) },
                            Modifier.width(width).padding(horizontal = Spacing.controlGap, vertical = Spacing.controlGap),
                            fontWeight = if (cell.isHeader) FontWeight.SemiBold else null,
                            textAlign = align,
                            fontSize = (size - 1).sp,
                            lineHeight = (size * 1.45f).sp,
                        )
                    }
                }
                HorizontalDivider(Modifier.width(width * columns), color = palette.line)
            }
        }
    }
}

@Composable
internal fun CopyText(content: String, label: String) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    Tool(R.drawable.ic_copy, label) {
        scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText(label, content))) }
    }
}

@Composable
internal fun CodePanel(source: String, language: String, size: Int) {
    val palette = colors
    val text = remember(source, language, palette) {
        val code = source.removeSuffix("\n")
        if (language != "diff") AnnotatedString(code)
        else buildAnnotatedString {
            code.lineSequence().forEachIndexed { index, line ->
                if (index > 0) append('\n')
                val color = when (line.firstOrNull()) {
                    '+' -> palette.positive
                    '-' -> palette.error
                    else -> palette.ink
                }
                withStyle(SpanStyle(color = color)) { append(line) }
            }
        }
    }
    Column(Modifier.fillMaxWidth().background(palette.soft, RoundedCornerShape(12.dp))) {
        Row(Modifier.padding(start = Spacing.itemGap), verticalAlignment = Alignment.CenterVertically) {
            Text(
                language.ifBlank { t("代码", "Code") },
                Modifier.weight(1f),
                color = palette.muted,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            CopyText(source, t("复制内容", "Copy contents"))
        }
        SelectionContainer {
            Text(
                text,
                Modifier.padding(horizontal = Spacing.itemGap).padding(bottom = Spacing.itemGap)
                    .horizontalScroll(rememberScrollState()),
                softWrap = false,
                fontFamily = mono,
                fontSize = (size - 1).sp,
                lineHeight = (size * 1.45f).sp,
            )
        }
    }
}
