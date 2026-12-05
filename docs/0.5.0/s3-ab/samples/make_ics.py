#!/usr/bin/env python3
"""The person's check data for chat request 3: an .ics written the way calendar apps export it.

    python3 docs/0.5.0/s3-ab/samples/make_ics.py OUT.ics

Dates are relative to today, so the file is made at check time: events tomorrow, in 3 days (TZID),
in 6 days (all-day, DATE value) and three outside the window (yesterday, in 9 days, in 30 days).
CRLF line ends, a folded SUMMARY line, a VTIMEZONE block and an escaped comma, as Apple Calendar and
Google Calendar export. Prints the three events that must be listed, in order.
"""
import datetime
import sys

today = datetime.date.today()


def day(n):
    return today + datetime.timedelta(days=n)


def stamp(d, hhmm):
    return d.strftime('%Y%m%d') + 'T' + hhmm + '00'


lines = [
    'BEGIN:VCALENDAR', 'VERSION:2.0', 'PRODID:-//Apple Inc.//macOS 27.0//EN', 'CALSCALE:GREGORIAN',
    'BEGIN:VTIMEZONE', 'TZID:Europe/Rome',
    'BEGIN:STANDARD', 'DTSTART:19701025T030000', 'TZOFFSETFROM:+0200', 'TZOFFSETTO:+0100',
    'RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU', 'END:STANDARD', 'END:VTIMEZONE',
    # outside: yesterday
    'BEGIN:VEVENT', 'UID:a1@example', f'DTSTART;TZID=Europe/Rome:{stamp(day(-1), "0900")}',
    f'DTEND;TZID=Europe/Rome:{stamp(day(-1), "1000")}', 'SUMMARY:Ieri: stand-up', 'END:VEVENT',
    # in window, listed second: in 3 days, TZID
    'BEGIN:VEVENT', 'UID:a2@example', f'DTSTART;TZID=Europe/Rome:{stamp(day(3), "1430")}',
    f'DTEND;TZID=Europe/Rome:{stamp(day(3), "1530")}', 'SUMMARY:Dentista\\, controllo annuale', 'END:VEVENT',
    # outside: in 9 days
    'BEGIN:VEVENT', 'UID:a3@example', f'DTSTART;TZID=Europe/Rome:{stamp(day(9), "1000")}',
    f'DTEND;TZID=Europe/Rome:{stamp(day(9), "1100")}', 'SUMMARY:Fuori finestra', 'END:VEVENT',
    # in window, listed third: all-day in 6 days
    'BEGIN:VEVENT', 'UID:a4@example', f'DTSTART;VALUE=DATE:{day(6).strftime("%Y%m%d")}',
    f'DTEND;VALUE=DATE:{day(7).strftime("%Y%m%d")}', 'SUMMARY:Compleanno di Marta', 'END:VEVENT',
    # in window, listed first: tomorrow, folded summary
    'BEGIN:VEVENT', 'UID:a5@example', f'DTSTART;TZID=Europe/Rome:{stamp(day(1), "0815")}',
    f'DTEND;TZID=Europe/Rome:{stamp(day(1), "0915")}',
    'SUMMARY:Riunione di progetto con il fornitore per la revisione del contratto di',
    '  manutenzione', 'DESCRIPTION:Sala B', 'END:VEVENT',
    # outside: in 30 days
    'BEGIN:VEVENT', 'UID:a6@example', f'DTSTART;TZID=Europe/Rome:{stamp(day(30), "1000")}',
    f'DTEND;TZID=Europe/Rome:{stamp(day(30), "1100")}', 'SUMMARY:Lontano', 'END:VEVENT',
    'END:VCALENDAR',
]

with open(sys.argv[1], 'w', newline='') as out:
    out.write('\r\n'.join(lines) + '\r\n')

print('Must list, in this order (and nothing else):')
print(f'  {day(1)} 08:15  Riunione di progetto con il fornitore per la revisione del contratto di manutenzione')
print(f'  {day(3)} 14:30  Dentista, controllo annuale')
print(f'  {day(6)} (all day)  Compleanno di Marta')
