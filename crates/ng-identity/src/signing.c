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

// Confirm that this running process satisfies the embedded helper's requirement
// and that the running application's signature seals that nested executable.
bool ng_matches_embedded_helper(int pid, const char *path) {
    SecCodeRef self = NULL, guest = NULL;
    SecStaticCodeRef bundle = NULL, helper = NULL;
    SecRequirementRef requirement = NULL;
    CFNumberRef number = CFNumberCreate(NULL, kCFNumberIntType, &pid);
    const void *key = kSecGuestAttributePid, *value = number;
    CFDictionaryRef attrs = number ? CFDictionaryCreate(NULL, &key, &value, 1,
        &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks) : NULL;
    CFURLRef url = CFURLCreateFromFileSystemRepresentation(NULL,
        (const UInt8 *)path, strlen(path), false);
    bool ok = attrs && url
        && SecCodeCopySelf(kSecCSDefaultFlags, &self) == errSecSuccess
        && SecCodeCheckValidity(self, kSecCSNoNetworkAccess, NULL) == errSecSuccess
        && SecCodeCopyStaticCode(self, kSecCSDefaultFlags, &bundle) == errSecSuccess
        && SecStaticCodeCheckValidity(bundle, kSecCSNoNetworkAccess | kSecCSCheckNestedCode,
                                      NULL) == errSecSuccess
        && SecStaticCodeCreateWithPath(url, kSecCSDefaultFlags, &helper) == errSecSuccess
        && SecCodeCopyDesignatedRequirement(helper, kSecCSDefaultFlags, &requirement) == errSecSuccess
        && SecCodeCopyGuestWithAttributes(NULL, attrs, kSecCSDefaultFlags, &guest) == errSecSuccess
        && SecCodeCheckValidity(guest, kSecCSNoNetworkAccess, requirement) == errSecSuccess;
    if (guest) CFRelease(guest);
    if (requirement) CFRelease(requirement);
    if (helper) CFRelease(helper);
    if (bundle) CFRelease(bundle);
    if (self) CFRelease(self);
    if (url) CFRelease(url);
    if (attrs) CFRelease(attrs);
    if (number) CFRelease(number);
    return ok;
}
