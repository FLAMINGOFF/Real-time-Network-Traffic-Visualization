#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>
#include <string.h>

// Keep code-signing evaluation offline, including certificate checks.
static const SecCSFlags flags = kSecCSNoNetworkAccess | kSecCSDoNotValidateResources;
static bool matches(SecStaticCodeRef code, CFStringRef text) {
    SecRequirementRef requirement = NULL;
    if (SecRequirementCreateWithString(text, kSecCSDefaultFlags, &requirement) != errSecSuccess)
        return false;
    bool result = SecStaticCodeCheckValidity(code, flags, requirement) == errSecSuccess;
    CFRelease(requirement);
    return result;
}

int ng_read_signing(const char *path, char *team, size_t capacity) {
    CFURLRef url = CFURLCreateFromFileSystemRepresentation(NULL, (const UInt8 *)path, strlen(path), false);
    if (!url) return 0;
    SecStaticCodeRef code = NULL;
    OSStatus status = SecStaticCodeCreateWithPath(url, kSecCSDefaultFlags, &code);
    CFRelease(url);
    if (status != errSecSuccess) return 0;
    int result = 0;
    status = SecStaticCodeCheckValidity(code, flags, NULL);
    if (status == errSecCSUnsigned) result = 1;
    else if (status == errSecCSSignatureFailed || status == errSecCSBadResource) result = 2;
    else if (status == errSecSuccess) {
        CFDictionaryRef info = NULL;
        if (SecCodeCopySigningInformation(code, kSecCSSigningInformation, &info) == errSecSuccess && info) {
            int sign_flags = 0;
            CFNumberRef n = CFDictionaryGetValue(info, kSecCodeInfoFlags);
            if (n && CFGetTypeID(n) == CFNumberGetTypeID())
                CFNumberGetValue(n, kCFNumberIntType, &sign_flags);
            CFStringRef tid = CFDictionaryGetValue(info, kSecCodeInfoTeamIdentifier);
            if (tid && CFGetTypeID(tid) == CFStringGetTypeID())
                CFStringGetCString(tid, team, capacity, kCFStringEncodingUTF8);
            if (sign_flags & 2) result = 3;
            else if (matches(code, CFSTR("anchor apple"))) result = 4;
            else if (matches(code, CFSTR("anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.9]"))) result = 5;
            else if (matches(code, CFSTR("anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13]"))) result = 6;
            CFRelease(info);
        }
    }
    CFRelease(code);
    return result;
}
