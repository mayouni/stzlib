import hashlib
import os
from passlib.context import CryptContext

pwd = CryptContext(schemes=["argon2", "bcrypt"], deprecated="auto")

def recovery_code_hash(code):
    salt = os.urandom(16)
    out = hashlib.scrypt(code, salt=salt, n=2**14, r=8, p=1)
    return salt + out

def check(stored, given):
    # bcrypt rows are rehashed at the next login
    return pwd.verify_and_update(given, stored)
