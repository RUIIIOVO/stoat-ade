"""Tencent Cloud SES transaction mail. Use a dedicated SendEmail-only CAM credential."""
import json
import os
import re


def configured():
    limit = os.environ.get("MAIL_LIMIT", "")
    return (bool(re.fullmatch(r"[0-9]{1,3}", limit)) and 0 < int(limit) <= 900
            and all(os.environ.get(k) for k in ("SES_SECRET_ID", "SES_SECRET_KEY", "SES_FROM"))
            and bool(re.fullmatch(r"[1-9][0-9]{0,9}", os.environ.get("SES_TEMPLATE_ID", ""))))


def deliver(recipient, code):
    from tencentcloud.common.credential import Credential
    from tencentcloud.common.profile.client_profile import ClientProfile
    from tencentcloud.common.profile.http_profile import HttpProfile
    from tencentcloud.ses.v20201002 import models, ses_client

    if not configured() or not re.fullmatch("[0-9]{6}", code):
        raise ValueError("Invalid mail settings")
    credentials = Credential(os.environ["SES_SECRET_ID"], os.environ["SES_SECRET_KEY"])
    profile = ClientProfile(httpProfile=HttpProfile(reqTimeout=8))
    client = ses_client.SesClient(credentials, "ap-hongkong", profile)
    request = models.SendEmailRequest()
    request.FromEmailAddress = "Stoat <" + os.environ["SES_FROM"] + ">"
    request.Destination = [recipient]
    request.Subject = "Stoat 登录验证码"
    request.TriggerType = 1
    request.Template = models.Template()
    request.Template.TemplateID = int(os.environ["SES_TEMPLATE_ID"])
    request.Template.TemplateData = json.dumps({"code": code})
    # Never automatically resend on timeout: a successful delivery may be in flight.
    response = client.SendEmail(request)
    if not response.MessageId:
        raise RuntimeError("Delivery not confirmed")
