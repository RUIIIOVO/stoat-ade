"""Login HTML. Only pass display fields here, never app secrets or OAuth responses."""
from html import escape
from pathlib import Path

TEMPLATE = Path(__file__).with_name("login.html").read_text(encoding="utf-8")
PROVIDERS = {"google": "Google", "github": "GitHub"}


def language(header):
    """Match supported browser languages by preference, then header order."""
    options = []
    for item in header.split(","):
        tag, _, params = item.strip().lower().partition(";")
        lang = tag.split("-")[0].strip()
        if lang not in {"zh", "en"}:
            continue
        try:
            weight = float(params.strip().removeprefix("q=")) if params else 1
        except ValueError:
            continue
        if 0 < weight <= 1:
            options.append((weight, lang))
    return max(options, key=lambda choice: choice[0], default=(0, "zh"))[1]


def form(csrf, route, label, fields="", style="primary"):
    return f'''<form method="post" action="/{route}">
        <input type="hidden" name="csrf" value="{escape(csrf)}">{fields}
        <button type="submit" class="{style}">{escape(label)}</button></form>'''


def address_line(caption, email):
    return f'<p>{escape(caption)}<bdi class="address">{escape(email)}</bdi></p>'


class View:
    def __init__(self, header):
        self.lang = language(header)
        self.can_switch_link = False

    def t(self, zh, en):
        return zh if self.lang == "zh" else en

    def render(self, title, body, status=""):
        icon = ""
        if status:
            path = "m8 12 3 3 5-6" if status == "success" else "M12 7v5m0 4v.1"
            icon = f'''<svg class="result {status}" width="44" height="44" viewBox="0 0 24 24"
                       aria-hidden="true" focusable="false">
                <circle cx="12" cy="12" r="12" fill="currentColor" opacity=".12"/>
                <path d="{path}" stroke="currentColor" stroke-width="1.6" fill="none"
                      stroke-linecap="round" stroke-linejoin="round"/></svg>'''
        scope = self.t("登录不会授予终端访问权限。", "Sign-in grants no terminal access.")
        if self.can_switch_link:
            body += '<a href="/link?new=1">' + self.t("输入其他绑定码", "Enter a different device code") + '</a>'
        page_title = title if "Stoat" in title else f"{title} · Stoat"
        return (TEMPLATE.replace("{{lang}}", self.t("zh-CN", "en"))
                .replace("{{page_title}}", escape(page_title))
                .replace("{{title}}", escape(title)).replace("{{scope}}", scope)
                .replace("{{status}}", icon).replace("{{body}}", body).encode())

    def link_list(self, links):
        title = self.t("继续绑定登录方式", "Resume account linking")
        self.can_switch_link = True
        choices = [f'<a href="{escape(url)}">{PROVIDERS[provider]} · {escape(hint)}</a>'
                   for url, provider, hint in links]
        return self.render(title, "".join(choices))

    def link_device(self, csrf):
        title = self.t("核对设备", "Check your device")
        hint = self.t("输入当前设备「账号与同步」里的 10 位绑定码。请勿使用他人提供的绑定码。",
                      "Enter the 10-character code shown in Account & Sync on this device. Never use a code sent by someone else.")
        fields = f'''<label for="device">{self.t("设备绑定码", "Device code")}</label>
            <input id="device" name="device" type="text" autocomplete="off" autocapitalize="characters"
                   spellcheck="false" maxlength="13" placeholder="XXXXX-XXXXX" required>'''
        return self.render(title, f"<p>{hint}</p>" + form(csrf, "link", self.t("核对账号", "Check account"), fields))

    def link_choice(self, csrf, provider, account):
        name = PROVIDERS[provider]
        title = self.t("添加登录方式", "Add sign-in method")
        caption = self.t("要添加登录方式的 Stoat 账号", "Your Stoat account")
        info = self.t(f"请确认这是你当前的账号。接下来授权 {name}，再验证原 Stoat 邮箱。不会创建新账号。",
                      f"Check this is your account. Authorize {name}, then verify your original Stoat email. No new account is created.")
        if provider == "google":
            info += self.t("Google 登录处于测试阶段。", " Google sign-in is in testing.")
        button = self.t(f"确认账号，继续授权 {name}", f"Continue with {name}")
        return self.render(title, address_line(caption, account) + f"<p>{info}</p>" + form(csrf, provider, button))

    def link_proof(self, csrf, provider, account, identity, *, confirm=False):
        name = PROVIDERS[provider]
        body = address_line(self.t("Stoat 账号", "Stoat account"), account)
        body += address_line(self.t(f"要绑定的 {name} 身份", f"{name} identity to link"), identity)
        if confirm:
            title = self.t("确认绑定", "Confirm link")
            note = self.t(f"绑定后，此 {name} 身份可以登录该 Stoat 账号并访问云端设置。原邮箱不会更改。若身份有误，请返回应用取消绑定。",
                          f"This {name} identity will be able to sign in and access your cloud settings. Your Stoat email stays the same. If either account is wrong, cancel in the app.")
            action = form(csrf, "approve", self.t(f"确认绑定 {name}", f"Link {name}"))
        else:
            title = self.t("验证原邮箱", "Verify your original email")
            note = self.t("验证码将发送至上方的 Stoat 邮箱。验证后还需确认绑定。",
                          "We’ll send a code to the Stoat email above. You’ll confirm the link after verification.")
            action = form(csrf, "email", self.t("向原邮箱发送验证码", "Send code to Stoat email"))
        return self.render(title, body + f"<p>{note}</p>" + action)

    def link_success(self, seconds):
        note = self.t(f"请在 {seconds} 秒内返回发起请求的 Stoat 设备，查看绑定结果。",
                      f"Return to Stoat on this device within {seconds} seconds to finish linking.")
        return self.render(self.t("已确认绑定请求", "Link request confirmed"), f"<p>{note}</p>", "success")

    def email_form(self, csrf):
        label = self.t("邮箱地址", "Email address")
        fields = f'''<label for="email">{label}</label>
            <input id="email" type="email" name="email" autocomplete="email" maxlength="254"
                   placeholder="you@example.com" autocapitalize="none" spellcheck="false" required>'''
        return form(csrf, "email", self.t("发送验证码", "Send code"), fields)

    def choose(self, csrf, enabled):
        methods = [form(csrf, key, self.t(f"使用 {name} 继续", f"Continue with {name}"), style="provider")
                   for key, name in PROVIDERS.items() if key in enabled]
        body = ""
        if methods:
            body = '<div class="providers">' + "".join(methods) + '</div>'
        if "email" in enabled:
            if methods:
                body += f'<div class="or">{self.t("或", "or")}</div>'
            body += self.email_form(csrf)
        if not body:
            return self.error("unavailable")
        intro = self.t("首次登录会创建账号。想绑定另一邮箱的登录方式？请先用原账号登录，再前往「账号与同步」。",
                       "First sign-in creates an account. To link a different email, sign in to your original account first and open Account & Sync.")
        if "google" in enabled:
            intro += self.t("Google 登录处于测试阶段。", " Google sign-in is in testing.")
        return self.render(self.t("登录 Stoat", "Sign in to Stoat"), f"<p>{intro}</p>" + body)

    def address(self, csrf, provider):
        name = PROVIDERS[provider]
        intro = self.t(f"{name} 未提供可用邮箱。请填写要与 {name} 绑定的邮箱，我们会发送验证码。",
                       f"{name} didn’t share a usable address. Enter the email you want to link and we’ll send a code.")
        return self.render(self.t("验证联系邮箱", "Verify your email"),
                           f"<p>{intro}</p>" + self.email_form(csrf))

    def verify_address(self, csrf, provider, email):
        name = PROVIDERS[provider]
        caption = self.t(f"请先验证邮箱，再确认是否绑定 {name}。",
                         f"Verify your email first. You can review the link to {name} before confirming.")
        return self.render(self.t("验证邮箱", "Verify your email"), address_line(caption, email)
                           + form(csrf, "email", self.t("发送验证码", "Send code")))

    def otp(self, csrf, email, status="", resend="1"):
        title = self.t("查看邮箱", "Check your email")
        body = address_line(self.t("我们已将验证码发送至", "We sent a code to"), email)
        if status == "expired":
            message = self.t("验证码已失效，请重新发送。", "This code expired. Request a new one.")
            body += f'<p class="feedback" role="alert">{message}</p>'
        else:
            hint = self.t("验证码在 5 分钟内有效。", "The code expires in 5 minutes.")
            invalid = status == "incorrect"
            if invalid:
                hint = self.t("验证码不正确，请重新输入。", "That code didn’t match. Try again.")
            elif status == "limited":
                hint = self.t("暂时无法重发。请使用上次收到的验证码。", "Use the last code we sent. You can’t resend yet.")
            alert = 'role="alert"' if status else ""
            label = self.t("6 位验证码", "6-digit code")
            fields = f'''<label for="code">{label}</label>
                <input id="code" name="code" type="text" inputmode="numeric" pattern="[0-9]{{6}}"
                       minlength="6" maxlength="6" autocomplete="one-time-code" spellcheck="false"
                       aria-invalid="{str(invalid).lower()}" aria-describedby="feedback" required>
                <p class="feedback" id="feedback" {alert}>{hint}</p>'''
            body += form(csrf, "verify", self.t("验证邮箱", "Verify email"), fields)
        body += form(csrf, "email", self.t("重新发送验证码", "Resend code"),
                     f'<input type="hidden" name="resend" value="{escape(resend)}">',
                     "primary" if status == "expired" else "resend")
        return self.render(title, body)

    def confirm(self, csrf, email, challenge, provider="", *, linked=False, existing=False):
        code = escape(challenge[:8].upper())
        name = PROVIDERS.get(provider)
        if name and linked:
            caption = self.t(f"使用已绑定的 {name} 登录", f"Signing in with your linked {name} account")
        elif name and existing:
            caption = self.t(f"确认后会将 {name} 绑定到已有账号。以后可通过 {name} 登录并读取云端设置。",
                             f"Link {name} to your existing account? Anyone signing in with this {name} identity can access your synced settings.")
        elif name:
            caption = self.t(f"确认后将为此邮箱登录或注册，并绑定 {name}。若已有其他邮箱的账号，请关闭此页，登录原账号后再添加登录方式。",
                             f"Confirm to sign in or register this email and link {name}. Already use a different email? Close this page, sign in to your original account and link it there.")
        else:
            caption = self.t("即将使用此邮箱登录或注册", "Signing in or registering with")
        compare = self.t("请核对 Stoat 显示的 8 位字符。若不一致或并非本人发起，请关闭此页。",
                         "Compare all 8 characters with Stoat. If they differ or you didn’t start this request, close this page.")
        body = address_line(caption, email) + f'<strong class="check" dir="ltr">{code}</strong><p>{compare}</p>'
        action = (self.t("一致，绑定并登录", "Codes match, link and sign in") if name and not linked
                  else self.t("一致，确认登录", "Codes match, sign in"))
        return self.render(self.t("核对登录设备", "Check your device"), body + form(csrf, "approve", action))

    def success(self, seconds):
        note = self.t(f"请在 {seconds} 秒内返回 Stoat 完成登录。",
                      f"Return to Stoat within {seconds} seconds to finish signing in.")
        return self.render(self.t("已确认登录", "Sign-in confirmed"), f"<p>{note}</p>", "success")

    def error(self, reason=""):
        # Whitelist public messages. Never show raw errors or provider responses.
        errors = {
            "设备码无效或已过期": ("设备码无效或已过期，请返回 Stoat 重新发起绑定。", "Invalid or expired device code. Start again from Stoat."),
            "绑定已过期或已取消": ("绑定已过期或已取消，请返回 Stoat。", "Link expired or cancelled. Return to Stoat."),
            "暂时无法添加登录方式": ("暂时无法添加登录方式，请稍后重试。", "Account linking is unavailable. Try again later."),
            "此登录方式已被使用，账号不会合并": ("此登录方式已被使用。原账号保持不变，账号不会合并。", "This sign-in method is already in use. Nothing was merged or replaced."),
            "stale": ("此页面已失效。请返回 Stoat 重新登录。", "This page expired. Start again from Stoat."),
            "busy": ("登录请求较多，请稍后重试。", "Too many sign-in requests. Try again later."),
            "unavailable": ("暂时无法登录。你仍可使用工作区和手机配对。",
                            "Sign-in is unavailable. You can still use your workspace and pair a phone."),
            "请从 Stoat 设置发起登录": ("请打开 Stoat 设置，重新发起登录。", "Start sign-in from Stoat settings."),
            "本次登录已过期，请返回 Stoat 重新登录": ("登录请求已过期。请返回 Stoat 重新登录。",
                                              "This request expired. Start again from Stoat."),
            "本次登录已结束，请返回 Stoat": ("本次登录已结束。请返回 Stoat。", "This request has ended. Return to Stoat."),
            "授权已失效，请重新登录": ("授权已失效。请返回 Stoat 重新登录。", "Authorization expired. Start again from Stoat."),
            "请输入有效的邮箱地址": ("邮箱地址无效。请返回 Stoat，核对地址后重试。",
                                "Invalid email address. Return to Stoat and check the address."),
            "邮箱服务尚未启用，暂时无法验证或绑定新身份": ("暂时无法验证邮箱或绑定新的登录方式。请稍后重试。",
                                                     "Email verification and account linking are unavailable. Try again later."),
            "发送次数已达限制，请稍后再试": ("发送次数已达上限。请稍后再试。", "Too many codes requested. Try again later."),
            "授权未完成。请返回 Stoat 重新选择登录方式": ("授权未完成。请返回 Stoat 重新选择登录方式。",
                                                    "Authorization cancelled. Choose another method in Stoat."),
            "验证码已失效，请重新登录": ("验证码已失效。请返回 Stoat 重新登录。", "This code expired. Start again from Stoat."),
            "账号的登录方式已变更，请重新登录": ("账号的登录方式已变更。请返回 Stoat 重新登录。",
                                           "The sign-in method changed. Start again from Stoat."),
            "此邮箱已有账号。请重新登录并验证邮箱后再绑定": ("此邮箱已有账号。请重新登录并验证邮箱后再绑定。",
                                                       "This email already has an account. Sign in again and verify the email before linking."),
            "此账号已绑定另一身份，请使用原登录方式。两个账号不会自动合并": (
                "此账号已绑定另一身份。请使用原登录方式，账号不会自动合并。",
                "This account is linked to another identity. Use the original sign-in method. Accounts won’t be merged."),
            "此登录方式已绑定其他账号。请使用原登录方式": ("此登录方式已绑定其他账号。请使用原登录方式。",
                                                    "This identity is linked to a different account. Use your original sign-in method."),
            "这次登录已经确认。请回到 Stoat，或重新发起登录": ("本次登录已经确认。请返回 Stoat 或重新发起登录。",
                                                        "You already confirmed this request. Return to Stoat or start again."),
        }
        message = self.t(*errors.get(reason.rstrip("。"), ("请返回 Stoat 重试，或选择其他登录方式。",
                                                           "Return to Stoat to try again or choose another sign-in method.")))
        return self.render(self.t("登录未完成", "Couldn’t sign in"), f'<p role="alert">{message}</p>', "error")
