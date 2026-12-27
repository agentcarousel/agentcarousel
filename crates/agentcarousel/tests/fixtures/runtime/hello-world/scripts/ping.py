import datetime
import platform

now = datetime.datetime.now(datetime.timezone.utc).isoformat()
print(f"SCRIPT_OK | OS={platform.system()} | TIME={now}")
